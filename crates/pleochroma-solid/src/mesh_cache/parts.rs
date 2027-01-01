//! The tables a mesh is drawn from (simplified rings, facet normals, centroids, extent), built
//! apart from the mesh so a draw of a bare `&SolidMesh` needs no copy of it: the tables are
//! built from a borrow and [`PreparedView`] pairs them with that same borrow.

use super::{
    FacetCountError, MeshExtent, PreparedRing, check_facet_count, facet_centroids_of,
    largest_piece_centroids,
};
use crate::raster;
use glam::{DVec3, Vec3};
use pleochroma::geometry::stone_metrics::SolidMesh;

/// Everything [`super::CachedMesh`] keeps next to its mesh that the rasterizer reads, without
/// the mesh itself.
#[derive(Debug)]
pub struct MeshParts {
    /// `(facet_id, simplified ring)`, see [`super::CachedMesh`].
    pub(super) rings: Vec<PreparedRing>,
    /// For each ring of `rings`, its index in [`SolidMesh::rings`].
    pub(super) ring_source: Vec<usize>,
    /// Per ring, per simplified edge: whether it is drawn; `None` on the planar path.
    pub(super) edge_visible: Option<Vec<Vec<bool>>>,
    /// Facet id -> mean of that facet's simplified ring.
    pub(super) facet_centroids: Vec<Option<Vec3>>,
    /// The flat normal of every facet, indexed by facet id.
    pub(super) facet_normals: Vec<Option<DVec3>>,
    /// How far the mesh reaches.
    pub(super) extent: MeshExtent,
}

impl MeshParts {
    /// Simplifies every ring of `mesh` (built from `facet_count` facets) and measures it.
    ///
    /// # Errors
    ///
    /// [`FacetCountError`] when the mesh has more facets than a `u32` id can number.
    pub(crate) fn of(mesh: &SolidMesh, facet_count: usize) -> Result<Self, FacetCountError> {
        let largest = mesh.rings.iter().map(|(id, _)| id + 1).max().unwrap_or(0);
        check_facet_count(facet_count.max(largest))?;
        let (mut dedup_scratch, mut source_scratch) = (Vec::new(), Vec::new());
        let mut rings = Vec::with_capacity(mesh.rings.len());
        let mut ring_source = Vec::with_capacity(mesh.rings.len());
        let mut edge_visible = mesh
            .edge_visible
            .as_ref()
            .map(|_| Vec::with_capacity(mesh.rings.len()));
        for (source, (facet_id, ring)) in mesh.rings.iter().enumerate() {
            let mut simplified = Vec::new();
            let ring_flags = mesh
                .edge_visible
                .as_ref()
                .and_then(|visible| visible.get(source))
                .map_or(&[][..], Vec::as_slice);
            raster::simplify_ring_scratch(
                ring,
                ring_flags,
                &mut dedup_scratch,
                &mut source_scratch,
                &mut simplified,
            );
            if simplified.len() >= 3 {
                if let Some(flags) = &mut edge_visible {
                    flags.push(raster::simplified_edge_flags(ring, &simplified, ring_flags));
                }
                ring_source.push(source);
                rings.push((check_facet_count(*facet_id)?, simplified));
            }
        }
        let facet_centroids = if mesh.piece_normals.is_some() {
            largest_piece_centroids(&rings, facet_count)
        } else {
            facet_centroids_of(&rings, facet_count)
        };
        Ok(Self {
            rings,
            ring_source,
            edge_visible,
            facet_centroids,
            facet_normals: raster::facet_normal_table(mesh),
            extent: MeshExtent::of(mesh),
        })
    }

    /// These tables paired with the `mesh` they were built from.
    pub(crate) fn view<'a>(&'a self, mesh: &'a SolidMesh) -> PreparedView<'a> {
        PreparedView {
            mesh,
            rings: &self.rings,
            ring_source: &self.ring_source,
            edge_visible: self.edge_visible.as_deref(),
            facet_normals: &self.facet_normals,
            facet_centroids: &self.facet_centroids,
            extent: self.extent,
        }
    }
}

/// What the rasterizer's fill pass reads of a mesh: borrowed from a [`super::CachedMesh`], or
/// from a bare mesh and its [`MeshParts`].
#[derive(Debug, Clone, Copy)]
pub struct PreparedView<'a> {
    pub(crate) mesh: &'a SolidMesh,
    pub(crate) rings: &'a [PreparedRing],
    pub(crate) ring_source: &'a [usize],
    pub(crate) edge_visible: Option<&'a [Vec<bool>]>,
    pub(crate) facet_normals: &'a [Option<DVec3>],
    pub(crate) facet_centroids: &'a [Option<Vec3>],
    pub(crate) extent: MeshExtent,
}

impl PreparedView<'_> {
    /// The world radius of the mesh's horizontal extent the orientation marker is scaled
    /// by, at least `1e-3`.
    pub(crate) const fn marker_radius(&self) -> f64 {
        self.extent.radius_xz.max(1e-3)
    }
}
