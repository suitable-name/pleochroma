//! Caches one [`SolidMesh`] build against the plane arrangement it was built from.
//!
//! It also keeps a one-time [`crate::raster::simplify_ring`] pass over every facet, so redraws
//! with the same planes (an orbit drag, say) never re-solve or re-simplify the mesh.
//!
//! Independent of every editor type: [`MeshCache::get_or_build`] takes a plain
//! `&[(Vec3, f32)]` plane slice (normal plus offset, `n . x <= m`, the convention of
//! `build_solid_mesh_geom` narrowed to `f32`). The desktop's `SolidPreviewState` converts
//! from editor types before calling it.
//!
//! # Cache key
//!
//! One entry only: a redraw always wants the current design. The entry is identified by
//! the stone's byte stream ([`stone_bytes`]): the plane and tool counts, every plane's
//! `f32` bit pattern in slice order, then the tools' fields. `Vec3`/`f32` do not implement
//! `Hash`, so the bits are streamed directly. The key is the FNV-1a hash of that stream
//! ([`fnv1a_64`]); FNV-1a is fixed, so keys reproduce across runs.
//!
//! The key only finds the entry. A hit also compares the stream the entry was stored with,
//! so two different stones whose keys collide never share a mesh. The stream starts with
//! the counts, so a plane list can never read as the planes plus tools of another stone.
//!
//! A concave stone ([`StoneGeometryBuf`] with tools) keys on
//! [`StoneGeometryBuf::cache_key`], the same stream with its tool bytes. With no tools it
//! equals the planar key, so a tool-free stone shares the slot.

#[cfg(test)]
use super::raster;
use crate::stone::{StoneGeometryBuf, planar_words, stone_bytes};
use extent::MarkerMemo;
use glam::{DVec3, Vec3};
use pleochroma::geometry::{
    ToolPrimitive,
    stone_metrics::{SolidIncompleteReason, SolidMesh, SolidStatus, build_solid_mesh_geom_owned},
};
use std::{
    cell::Cell,
    sync::{Arc, Mutex},
};

thread_local! {
    /// How many [`CachedMesh`] entries this thread has built, see [`cached_meshes_built`].
    static BUILT: Cell<u64> = const { Cell::new(0) };
}

/// How many [`CachedMesh`] entries the calling thread has built so far.
///
/// A test takes the
/// difference around a call to show how many meshes the call prepared (a copy of the mesh and
/// its rings each time): the count of one thread, so concurrent tests do not disturb it.
#[must_use]
pub fn cached_meshes_built() -> u64 {
    BUILT.with(Cell::get)
}

mod extent;
mod parts;
mod status;

pub use crate::stone::fnv1a_64;
pub(crate) use extent::MeshExtent;
#[cfg(test)]
pub(crate) use extent::{EXTENT_MEASURES, MARKER_RESOLVES};
pub(crate) use parts::{MeshParts, PreparedView};
pub use status::{degenerate_sentence, too_many_facets_sentence, unbounded_sentence};

/// The shared message when solid reconstruction cannot classify the geometry.
#[must_use]
pub fn incomplete_sentence(reason: SolidIncompleteReason) -> String {
    format!("Solid reconstruction did not finish ({reason}).")
}

/// The key of a tool-free arrangement given as `n . x <= m` tuples; equal to
/// [`StoneGeometryBuf::cache_key`] of the same planes.
fn hash_planes(planes: &[(Vec3, f32)], preform_planes: usize) -> u64 {
    fnv1a_64(stone_bytes(planar_words(planes), &[], preform_planes))
}

/// One facet's ring after [`crate::raster::simplify_ring`] has collapsed it to its true
/// corners -- built once per cache miss, consumed every frame by `render_prepared`.
///
/// The facet id is a `u32` here, converted once when the cache entry is built
/// ([`CachedMesh::build`] refuses a mesh whose ids do not fit): every pick id, mark lookup and
/// label spot downstream reads it as is.
type PreparedRing = (u32, Vec<DVec3>);

/// A mesh with more facets than a facet id (a `u32`, shifted by one in the pick buffers) can
/// number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FacetCountError {
    /// The number of facets the mesh would need ids for.
    pub facets: usize,
}

impl std::fmt::Display for FacetCountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "a mesh of {} facets has more facets than a facet id can number",
            self.facets
        )
    }
}

impl std::error::Error for FacetCountError {}

/// The facet ids `0..facet_count` as `u32`s, with room for the `+ 1` of a pick buffer entry:
/// the count itself must fit a `u32`.
///
/// # Errors
///
/// [`FacetCountError`] when `facet_count` does not fit a `u32`.
pub fn check_facet_count(facet_count: usize) -> Result<u32, FacetCountError> {
    u32::try_from(facet_count).map_err(|_| FacetCountError {
        facets: facet_count,
    })
}

/// Two simplified-ring corners closer than this (world units) are one corner in
/// [`CachedMesh::corner_points`].
const CORNER_MERGE_EPS: f64 = 1e-6;

/// Every distinct corner of the simplified `rings`, merged within
/// [`CORNER_MERGE_EPS`]. Deterministic: the points are sorted by `(x, y, z)` and
/// each is compared only against the already-accepted corners whose `x` lies within
/// the merge distance (no hashing, so no iteration-order dependence).
/// Each ring vertex contributes its facet id only to the corner it merges into.
fn distinct_corners(rings: &[PreparedRing]) -> (Vec<Vec3>, Vec<Vec<u32>>) {
    let mut points: Vec<_> = rings
        .iter()
        .flat_map(|(id, ring)| ring.iter().map(move |&point| (point, *id)))
        .collect();
    points.sort_by(|(a, _), (b, _)| {
        a.x.total_cmp(&b.x)
            .then(a.y.total_cmp(&b.y))
            .then(a.z.total_cmp(&b.z))
    });
    let merge_distance_squared = CORNER_MERGE_EPS * CORNER_MERGE_EPS;
    let mut corners: Vec<(DVec3, Vec<u32>)> = Vec::new();
    for (point, id) in points {
        let duplicate = corners
            .iter_mut()
            .rev()
            .take_while(|(corner, _)| point.x - corner.x <= CORNER_MERGE_EPS)
            .find(|(corner, _)| corner.distance_squared(point) <= merge_distance_squared);
        if let Some((_, facets)) = duplicate {
            facets.push(id);
        } else {
            corners.push((point, vec![id]));
        }
    }
    corners
        .into_iter()
        .map(|(point, mut facets)| {
            // Several pieces of one facet can meet here.
            facets.sort_unstable();
            facets.dedup();
            (point.as_vec3(), facets)
        })
        .unzip()
}

/// `facet_centroids[facet_id]` for every one of `plane_count` planes: the arithmetic
/// mean of that facet's simplified ring, `None` for a plane with no ring (cut away
/// entirely, or collapsed below three corners).
fn facet_centroids_of(rings: &[PreparedRing], plane_count: usize) -> Vec<Option<Vec3>> {
    let mut centroids = vec![None; plane_count];
    for (facet_id, ring) in rings {
        if let Some(slot) = centroids.get_mut(*facet_id as usize) {
            let sum: DVec3 = ring.iter().copied().sum();
            *slot = Some((sum / ring.len() as f64).as_vec3());
        }
    }
    centroids
}

/// `centroids[facet_id]` for a concave stone: the mean of the simplified ring of that
/// facet's *largest* piece (3-D area, first piece wins a tie).
///
/// A facet cut by a tool has several convex pieces, and the last-ring-wins rule of
/// [`facet_centroids_of`] would hand back an arbitrary small one; the largest piece
/// is where a hit-test or a label is most likely to land on the facet.
fn largest_piece_centroids(rings: &[PreparedRing], facet_count: usize) -> Vec<Option<Vec3>> {
    let mut best: Vec<Option<(f64, Vec3)>> = vec![None; facet_count];
    for (facet_id, ring) in rings {
        let Some(slot) = best.get_mut(*facet_id as usize) else {
            continue;
        };
        let origin = ring[0];
        let doubled_area = ring
            .windows(2)
            .map(|pair| (pair[0] - origin).cross(pair[1] - origin))
            .sum::<DVec3>()
            .length();
        if slot.is_none_or(|(area, _)| doubled_area > area) {
            let sum: DVec3 = ring.iter().copied().sum();
            *slot = Some((doubled_area, (sum / ring.len() as f64).as_vec3()));
        }
    }
    best.into_iter()
        .map(|entry| entry.map(|(_, centroid)| centroid))
        .collect()
}

/// A [`SolidMesh`] plus every facet's pre-simplified ring, ready for
/// [`SolidRasterizer::render_prepared`]. Only [`MeshCache::get_or_build`] builds one.
#[derive(Debug)]
pub struct CachedMesh {
    /// Mesh built from the plane arrangement.
    pub mesh: SolidMesh,
    /// `(facet_id, simplified ring)`, skipping any facet whose ring has fewer than 3
    /// points after simplification, in [`SolidMesh::rings`]'s own order.
    pub(super) rings: Vec<PreparedRing>,
    /// For each entry of `rings`, its index in [`SolidMesh::rings`] (and so in
    /// `piece_normals` / `edge_visible`), since a ring that collapses below three
    /// corners is skipped and the two lists drift apart.
    pub(super) ring_source: Vec<usize>,
    /// Per entry of `rings`, per simplified edge `i -> i + 1`: whether it is drawn
    /// (see [`SolidMesh::edge_visible`]). `None` on the planar path.
    pub(super) edge_visible: Option<Vec<Vec<bool>>>,
    /// Every distinct corner of the simplified rings (merged within 1e-6 world
    /// units), built once with the mesh and shared by `Arc` with every frame drawn
    /// from it.
    pub corner_points: Arc<Vec<Vec3>>,
    /// For each entry in [`Self::corner_points`], the sorted, unique facet ids of
    /// the simplified rings with a vertex there, in the rasterizer's numbering.
    pub corner_facets: Arc<Vec<Vec<u32>>>,
    /// Facet id -> mean of that facet's simplified ring (`None` for a facet with no
    /// ring), one entry per facet (plane or tool) the mesh was built from; built
    /// once, `Arc`-shared. On a concave stone the ring is the facet's largest piece.
    pub facet_centroids: Arc<Vec<Option<Vec3>>>,
    /// The flat normal of every facet, indexed by facet id (the planar path's normal source),
    /// built once with the mesh.
    pub(super) facet_normals: Vec<Option<DVec3>>,
    /// How far the mesh reaches, measured once with the mesh.
    pub(super) extent: MeshExtent,
    /// The meet-point markers last asked for, with the facet pairs they were resolved from.
    marker_memo: Mutex<MarkerMemo>,
}

impl CachedMesh {
    /// The cache entry of a bare `mesh`, for a caller that keeps one mesh and draws it
    /// repeatedly through the `*_prepared` entry points (the facet count is read off the
    /// mesh's rings).
    ///
    /// # Errors
    ///
    /// [`FacetCountError`] when the mesh has more facets than a `u32` id can number.
    pub fn from_mesh(mesh: SolidMesh) -> Result<Self, FacetCountError> {
        let facet_count = mesh.rings.iter().map(|(id, _)| id + 1).max().unwrap_or(0);
        Self::build(mesh, facet_count)
    }

    /// Prepares `mesh`, built from `facet_count` facets (planes plus tools): simplifies every
    /// ring once and converts the facet ids to `u32` once.
    ///
    /// # Errors
    ///
    /// [`FacetCountError`] when the mesh has more facets than a `u32` id can number: the
    /// largest id its rings or `facet_count` name does not fit.
    pub(crate) fn build(mesh: SolidMesh, facet_count: usize) -> Result<Self, FacetCountError> {
        let parts = MeshParts::of(&mesh, facet_count)?;
        BUILT.with(|built| built.set(built.get() + 1));
        let (corner_points, corner_facets) = distinct_corners(&parts.rings);
        Ok(Self {
            mesh,
            rings: parts.rings,
            ring_source: parts.ring_source,
            edge_visible: parts.edge_visible,
            corner_points: Arc::new(corner_points),
            corner_facets: Arc::new(corner_facets),
            facet_centroids: Arc::new(parts.facet_centroids),
            facet_normals: parts.facet_normals,
            extent: parts.extent,
            marker_memo: Mutex::new(None),
        })
    }

    /// What the rasterizer's fill pass reads of this entry.
    pub(crate) fn view(&self) -> PreparedView<'_> {
        PreparedView {
            mesh: &self.mesh,
            rings: &self.rings,
            ring_source: &self.ring_source,
            edge_visible: self.edge_visible.as_deref(),
            facet_normals: &self.facet_normals,
            facet_centroids: &self.facet_centroids,
            extent: self.extent,
        }
    }

    /// The largest distance from the origin to any of this mesh's own vertices,
    /// in the same model units [`SolidMesh::positions`] uses.
    ///
    /// The solver's origin is the centre every facet plane's offset is expressed
    /// against, so no separate centroid pass is needed. Sizes the orbit camera's
    /// distance clamp ([`crate::preview::camera::orbit_distance_bounds`]) to the loaded design.
    /// `0.0` for an empty mesh. Measured once, when the mesh is built.
    #[must_use]
    pub const fn bounding_radius(&self) -> f64 {
        self.extent.bounding_radius
    }
}

/// What one build of a stone came to: a [`CachedMesh`], or the [`SolidStatus`] explaining
/// why the arrangement does not close, so a caller can show a real reason instead of an
/// empty viewport.
#[derive(Debug)]
enum Outcome {
    Closed(Box<CachedMesh>),
    Other(SolidStatus),
    /// The stone closed, but with more facets than a facet id can number.
    TooManyFacets,
}

/// The cache slot: an [`Outcome`] together with the stone it was built from.
///
/// `key` finds the entry; `identity` ([`stone_bytes`]) is what a hit must equal.
#[derive(Debug)]
struct CacheEntry {
    key: u64,
    identity: Vec<u8>,
    outcome: Outcome,
}

/// Builds the [`Outcome`] of `widened` planes minus `tools`; `facet_count` is the plane
/// count plus the tool count.
fn build_outcome(
    widened: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
    facet_count: usize,
    preform_planes: usize,
) -> Outcome {
    match build_solid_mesh_geom_owned(widened, tools, preform_planes) {
        SolidStatus::Closed(mesh) => match CachedMesh::build(mesh, facet_count) {
            Ok(cached) => Outcome::Closed(Box::new(cached)),
            Err(FacetCountError { .. }) => Outcome::TooManyFacets,
        },
        other => Outcome::Other(other),
    }
}

/// Single-slot mesh cache keyed by [`StoneGeometryBuf::cache_key`] -- see this module's doc
/// comment.
///
/// [`Self::last_closed`] is the last mesh that closed, the current one included, or, while the CURRENT stone does not close, the closed one before it, so a
/// later arrangement that fails to close (a mid-keystroke
/// [`SolidStatus::Unbounded`]/[`SolidStatus::Degenerate`] edit) can still show the last
/// closed solid. An incomplete reconstruction suppresses this fallback. It is
/// `None` before the very first closed build and after [`Self::clear`].
#[derive(Debug, Default)]
pub struct MeshCache {
    entry: Option<CacheEntry>,
    previous_closed: Option<Box<CachedMesh>>,
    builds: u64,
}

impl MeshCache {
    /// Rebuilds only when `planes` is a different arrangement from the last call;
    /// otherwise returns the cached mesh. Returns `None` when the arrangement is not
    /// [`SolidStatus::Closed`], remembering the status for [`Self::status_message`]/
    /// [`Self::status`]. [`Self::last_closed`] can serve the previous mesh during ordinary edits.
    pub fn get_or_build(&mut self, planes: &[(Vec3, f32)]) -> Option<&CachedMesh> {
        self.get_or_build_with_preform(planes, 0)
    }

    /// [`Self::get_or_build`] for a stone whose leading `preform_planes` planes are the
    /// rough's own: a cut plane lying in one of those walls owns the face (see
    /// [`pleochroma::geometry::stone_metrics::build_solid_mesh_owned`]). The count is part of
    /// the cache identity, and `0` is the plain rule with the same key as
    /// [`Self::get_or_build`].
    pub fn get_or_build_with_preform(
        &mut self,
        planes: &[(Vec3, f32)],
        preform_planes: usize,
    ) -> Option<&CachedMesh> {
        self.lookup_or_build(
            hash_planes(planes, preform_planes),
            stone_bytes(planar_words(planes), &[], preform_planes),
            || {
                let widened: Vec<(DVec3, f64)> = planes
                    .iter()
                    .map(|&(n, m)| {
                        (
                            DVec3::new(f64::from(n.x), f64::from(n.y), f64::from(n.z)),
                            f64::from(m),
                        )
                    })
                    .collect();
                build_outcome(&widened, &[], planes.len(), preform_planes)
            },
        )
    }

    /// [`Self::get_or_build`] for a stone that may carry concave tools.
    ///
    /// Keyed on [`StoneGeometryBuf::cache_key`], which equals the planar key when
    /// `geometry.tools` is empty, so a tool-free `geometry` shares its cache slot
    /// with the same planes passed to [`Self::get_or_build`] and builds the
    /// identical mesh. Tool `k` is facet id `planes.len() + k`.
    pub fn get_or_build_geometry(&mut self, geometry: &StoneGeometryBuf) -> Option<&CachedMesh> {
        self.get_or_build_geometry_keyed(geometry.cache_key(), geometry)
    }

    /// [`Self::get_or_build_geometry`] with the caller's own `key`, which should be
    /// `geometry.cache_key()` of this very `geometry`.
    ///
    /// Lets a caller that already hashed the stone skip hashing the plane list again.
    /// A redraw looks the same stone up twice, to name an unbounded tier and to render it.
    /// A hit also compares the stone itself, so a wrong `key` costs a rebuild and never
    /// returns another stone's mesh.
    fn get_or_build_geometry_keyed(
        &mut self,
        key: u64,
        geometry: &StoneGeometryBuf,
    ) -> Option<&CachedMesh> {
        self.lookup_or_build(key, geometry.identity_bytes(), || {
            let widened: Vec<(DVec3, f64)> = geometry
                .planes
                .iter()
                .map(|plane| plane.to_halfspace_f64())
                .collect();
            build_outcome(
                &widened,
                &geometry.tools,
                geometry.as_geometry().facet_count(),
                geometry.preform_plane_count,
            )
        })
    }

    /// The shared body of every `get_or_build*` entry point: a hit needs the same `key`
    /// and the same `identity` stream as the stored entry; otherwise `build` runs and
    /// only then replaces the entry, so a panic inside it leaves the cache as it was.
    fn lookup_or_build(
        &mut self,
        key: u64,
        identity: impl Iterator<Item = u8> + Clone,
        build: impl FnOnce() -> Outcome,
    ) -> Option<&CachedMesh> {
        let hit = self.entry.as_ref().is_some_and(|entry| {
            entry.key == key && entry.identity.iter().copied().eq(identity.clone())
        });
        if !hit {
            self.builds = self.builds.saturating_add(1);
            let outcome = build();
            self.install(CacheEntry {
                key,
                identity: identity.collect(),
                outcome,
            });
        }
        match self.entry.as_ref().map(|entry| &entry.outcome) {
            Some(Outcome::Closed(cached)) => Some(cached.as_ref()),
            _ => None,
        }
    }

    /// Makes `entry` the current one. The outgoing mesh is kept as `previous_closed` when
    /// it was closed and `entry` is not; a closed `entry` is the last closed mesh itself.
    fn install(&mut self, entry: CacheEntry) {
        let closed_now = matches!(entry.outcome, Outcome::Closed(_));
        let outgoing = self.entry.replace(entry);
        if closed_now {
            self.previous_closed = None;
        } else if let Some(CacheEntry {
            outcome: Outcome::Closed(mesh),
            ..
        }) = outgoing
        {
            self.previous_closed = Some(mesh);
        }
    }

    /// How many meshes this cache has built so far (a hit builds nothing). What a test
    /// counts to show that a redraw reused the mesh instead of rebuilding it.
    #[must_use]
    pub const fn build_count(&self) -> u64 {
        self.builds
    }

    /// Forgets the entry, its status and the last closed mesh: the next call builds, and
    /// [`Self::last_closed`] is `None` until it closes. For a caller that moves to another
    /// design, whose old stone must not be drawn as a stand-in for the new one.
    pub fn clear(&mut self) {
        self.entry = None;
        self.previous_closed = None;
    }

    /// The latest closed mesh, including a held-over mesh during an ordinary invalid edit.
    /// An incomplete rebuild suppresses the held-over mesh while that result is current.
    #[must_use]
    pub fn last_closed(&self) -> Option<&CachedMesh> {
        match &self.entry {
            Some(CacheEntry {
                outcome: Outcome::Closed(mesh),
                ..
            }) => Some(mesh.as_ref()),
            Some(CacheEntry {
                outcome: Outcome::Other(SolidStatus::Incomplete { .. }),
                ..
            }) => None,
            _ => self.previous_closed.as_deref(),
        }
    }

    /// The raw [`SolidStatus`] behind the last [`Self::get_or_build`] failure, or
    /// `None` when the last build was `Closed` (or nothing built yet). Lets a caller
    /// with enough context on hand (a `Design`/solved masts) build a better message
    /// than [`Self::status_message`]'s generic one -- e.g. naming the tier that owns
    /// an `Unbounded` arrangement's escaping plane index via
    /// `pleochroma_cut_core::Design::tier_for_plane_index` -- without this module
    /// taking on that dependency itself (see the module doc comment).
    #[must_use]
    pub const fn status(&self) -> Option<&SolidStatus> {
        match &self.entry {
            Some(CacheEntry {
                outcome: Outcome::Other(status),
                ..
            }) => Some(status),
            _ => None,
        }
    }

    /// A short human-readable reason the last [`Self::get_or_build`] call returned
    /// `None`, empty when the last build was `Closed` (or nothing built yet). The
    /// wording is kept here so this module stays independent of editor types. A caller
    /// with a `Design` should prefer [`Self::status`], which can name the owning tiers.
    #[must_use]
    pub fn status_message(&self) -> String {
        match self.entry.as_ref().map(|entry| &entry.outcome) {
            // No design here to name an escaping plane's tier: the sentence names none (the
            // preview's own status does, through the facet provenance).
            Some(Outcome::Other(SolidStatus::Unbounded { .. })) => status::unbounded_sentence(&[]),
            Some(Outcome::Other(SolidStatus::Incomplete { reason })) => {
                incomplete_sentence(*reason)
            }
            Some(Outcome::Other(SolidStatus::Degenerate { vertex_count, .. })) => {
                status::degenerate_sentence(*vertex_count)
            }
            Some(Outcome::TooManyFacets) => status::too_many_facets_sentence(),
            // A closed stone has nothing to explain, and a `Closed` status is never stored as
            // `Other`.
            Some(Outcome::Closed(_) | Outcome::Other(SolidStatus::Closed(_))) | None => {
                String::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::{geometry::stone_metrics::build_solid_mesh, optics::raytracer::Camera};
    use raster::{SolidRasterizer, SolidStyle};

    fn box_planes(y_half: f32) -> Vec<(Vec3, f32)> {
        vec![
            (Vec3::X, 1.0),
            (Vec3::NEG_X, 1.0),
            (Vec3::Y, y_half),
            (Vec3::NEG_Y, y_half),
            (Vec3::Z, 1.0),
            (Vec3::NEG_Z, 1.0),
        ]
    }

    /// Two parallel, opposite-facing planes never bound a solid (nothing closes off
    /// `x`/`z`); `build_solid_mesh` reports it `Unbounded`.
    fn unbounded_planes() -> Vec<(Vec3, f32)> {
        vec![(Vec3::X, 1.0), (Vec3::NEG_X, 1.0)]
    }

    /// A cylinder along `z` lying across the top of the unit box of [`box_planes`]:
    /// a groove, so the stone is genuinely concave.
    fn groove() -> ToolPrimitive {
        ToolPrimitive::cylinder(Vec3::new(0.0, 0.6, 0.0), Vec3::Z, 0.3, 2.0)
    }

    fn grooved_box() -> StoneGeometryBuf {
        StoneGeometryBuf {
            tools: vec![groove()],
            placements: vec![(0, 0)],
            ..StoneGeometryBuf::from_halfspaces(&box_planes(0.6))
        }
    }

    #[test]
    fn cache_key_equals_the_planar_key_when_tools_are_empty() {
        let planes = box_planes(0.6);
        let planar = StoneGeometryBuf::from_halfspaces(&planes);
        assert_eq!(planar.cache_key(), hash_planes(&planes, 0));
        assert_eq!(planar.halfspaces(), planes, "the plane conversion is exact");

        let grooved = grooved_box();
        assert_ne!(grooved.cache_key(), planar.cache_key());
        let mut other_tool = grooved_box();
        other_tool.tools[0].origin[1] = 0.5;
        assert_ne!(other_tool.cache_key(), grooved.cache_key());
        let mut renamed = grooved_box();
        renamed.placements = vec![(3, 4)];
        assert_eq!(
            renamed.cache_key(),
            grooved.cache_key(),
            "placements are bookkeeping, not geometry"
        );
    }

    #[test]
    fn a_tool_free_geometry_shares_the_planar_cache_slot() {
        let mut cache = MeshCache::default();
        let planes = box_planes(0.6);
        let planar = cache.get_or_build(&planes).unwrap();
        let planar_address = std::ptr::from_ref(planar);
        let planar_positions = planar.mesh.positions.clone();
        let geometry = StoneGeometryBuf::from_halfspaces(&planes);
        let via_geometry = cache.get_or_build_geometry(&geometry).unwrap();
        assert_eq!(via_geometry.mesh.positions, planar_positions);
        assert!(via_geometry.mesh.piece_normals.is_none());
        assert!(
            std::ptr::eq(via_geometry, planar_address),
            "the same stone is a hit: the very mesh the first call built"
        );
    }

    mod facet_count_tests;
    mod identity_tests;
    mod timing;

    #[test]
    fn a_grooved_box_builds_a_concave_mesh_with_one_centroid_per_facet() {
        let mut cache = MeshCache::default();
        let stone = grooved_box();
        let cached = cache.get_or_build_geometry(&stone).expect("closes");
        assert!(cached.mesh.piece_normals.is_some());
        assert!(cached.edge_visible.is_some());
        assert_eq!(cached.ring_source.len(), cached.rings.len());
        assert_eq!(cached.facet_centroids.len(), 7, "six planes plus one tool");
        assert!(
            cached.facet_centroids[6].is_some(),
            "the tool surface has a centroid"
        );
        let planar_top = cached.facet_centroids[2].expect("the +Y facet survives");
        assert!(
            planar_top.y > 0.5,
            "taken from a piece lying on the top plane"
        );
    }

    // The reuse of the cached mesh for identical planes is asserted by build count and by
    // identity in `identity_tests::identical_planes_are_a_hit_by_identity`.

    #[test]
    fn changed_planes_rebuild_a_different_mesh() {
        let mut cache = MeshCache::default();
        let narrow = cache.get_or_build(&box_planes(0.6)).unwrap().mesh.clone();
        let wide = cache.get_or_build(&box_planes(0.9)).unwrap().mesh.clone();
        let narrow_y_extent: f64 = narrow
            .positions
            .iter()
            .map(|p| p.y)
            .fold(f64::NEG_INFINITY, f64::max);
        let wide_y_extent: f64 = wide
            .positions
            .iter()
            .map(|p| p.y)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            wide_y_extent > narrow_y_extent,
            "changing the plane offset must change the cached mesh"
        );
    }

    mod state_tests;
}
