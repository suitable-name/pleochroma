//! What a [`CachedMesh`] keeps besides its rings so that no frame measures or resolves the
//! mesh again: how far it reaches ([`MeshExtent`]) and the meet-point markers of the last
//! facet pairs asked for.

use super::CachedMesh;
use glam::DVec3;
use pleochroma::geometry::stone_metrics::SolidMesh;
use std::sync::{Arc, PoisonError};

/// The facet pairs the kept meet-point markers were resolved from, and the points.
pub(super) type MarkerMemo = Option<(Vec<(u32, u32)>, Arc<[DVec3]>)>;

/// How far a [`SolidMesh`] reaches, measured in one pass over its vertices when the mesh is
/// built, so the per-frame consumers (the orientation marker, the diagram layout, the orbit
/// camera's distance clamp) never walk the vertices again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshExtent {
    /// The largest distance from the origin to a vertex; `0.0` for an empty mesh.
    pub bounding_radius: f64,
    /// The largest distance from the vertical axis (`x` and `z` only); `0.0` when empty.
    pub radius_xz: f64,
    /// The largest `|x|`; `0.0` when empty.
    pub reach_x: f64,
    /// The largest `|y|`; `0.0` when empty.
    pub reach_y: f64,
    /// The largest `|z|`; `0.0` when empty.
    pub reach_z: f64,
    /// The lowest `y`; `f64::INFINITY` when empty.
    pub min_y: f64,
    /// The highest `y`; `f64::NEG_INFINITY` when empty.
    pub max_y: f64,
}

#[cfg(test)]
thread_local! {
    /// How many times this thread measured a mesh: the probe of the tests that show a frame
    /// reads the extent kept with the mesh instead of measuring it again.
    pub(crate) static EXTENT_MEASURES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// How many times this thread resolved meet-point markers on a cache entry
    /// ([`CachedMesh::marker_points_with`] ran its resolver): the probe of the tests that show
    /// a frame draws the markers kept with the entry instead of resolving them again.
    pub(crate) static MARKER_RESOLVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl MeshExtent {
    /// Measures `mesh`.
    #[must_use]
    pub fn of(mesh: &SolidMesh) -> Self {
        #[cfg(test)]
        EXTENT_MEASURES.with(|count| count.set(count.get() + 1));
        let mut extent = Self {
            bounding_radius: 0.0,
            radius_xz: 0.0,
            reach_x: 0.0,
            reach_y: 0.0,
            reach_z: 0.0,
            min_y: f64::INFINITY,
            max_y: f64::NEG_INFINITY,
        };
        for p in &mesh.positions {
            extent.bounding_radius = extent.bounding_radius.max(p.length());
            extent.radius_xz = extent.radius_xz.max(p.x.hypot(p.z));
            extent.reach_x = extent.reach_x.max(p.x.abs());
            extent.reach_y = extent.reach_y.max(p.y.abs());
            extent.reach_z = extent.reach_z.max(p.z.abs());
            extent.min_y = extent.min_y.min(p.y);
            extent.max_y = extent.max_y.max(p.y);
        }
        extent
    }
}

impl CachedMesh {
    /// The world radius of the mesh's horizontal extent the orientation marker is scaled
    /// by, at least `1e-3`.
    ///
    /// The draw reads it through [`super::PreparedView::marker_radius`]; this is the entry's
    /// own answer, which the tests compare with it.
    #[cfg(test)]
    pub(crate) const fn marker_radius(&self) -> f64 {
        self.extent.radius_xz.max(1e-3)
    }

    /// The meet-point markers of `pairs`, resolved by `compute` the first time and kept
    /// with this mesh: while the pairs stay the same, a later call returns the kept points
    /// and runs nothing. A different pair list replaces the kept one.
    pub(crate) fn marker_points_with(
        &self,
        pairs: &[(u32, u32)],
        compute: impl FnOnce() -> Vec<DVec3>,
    ) -> Arc<[DVec3]> {
        let mut memo = self
            .marker_memo
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((kept_pairs, points)) = memo.as_ref()
            && kept_pairs.as_slice() == pairs
        {
            return Arc::clone(points);
        }
        #[cfg(test)]
        MARKER_RESOLVES.with(|count| count.set(count.get() + 1));
        let points: Arc<[DVec3]> = compute().into();
        *memo = Some((pairs.to_vec(), Arc::clone(&points)));
        points
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mesh with one vertex per axis direction and a vertical spread.
    fn spread_mesh() -> SolidMesh {
        SolidMesh {
            positions: vec![
                DVec3::new(2.0, 0.5, 0.0),
                DVec3::new(0.0, -1.5, 3.0),
                DVec3::new(-1.0, 4.0, -1.0),
            ],
            ..SolidMesh::default()
        }
    }

    /// The extent equals the walks it replaces: the bounding radius, the orientation
    /// marker's radius, and the reach and vertical range of the diagram layout.
    #[test]
    fn the_extent_equals_the_per_frame_walks_it_replaces() {
        let mesh = spread_mesh();
        let extent = MeshExtent::of(&mesh);
        let bounding = mesh
            .positions
            .iter()
            .map(|p| p.length())
            .fold(0.0, f64::max);
        let marker = mesh
            .positions
            .iter()
            .fold(1e-3_f64, |acc, p| acc.max(p.x.hypot(p.z)));
        assert_eq!(extent.bounding_radius.to_bits(), bounding.to_bits());
        assert_eq!(extent.radius_xz.max(1e-3).to_bits(), marker.to_bits());
        let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
        assert!(close(extent.reach_x, 2.0) && close(extent.reach_y, 4.0));
        assert!(close(extent.reach_z, 3.0));
        assert!(close(extent.min_y, -1.5) && close(extent.max_y, 4.0));
        let empty = MeshExtent::of(&SolidMesh::default());
        assert!(close(empty.bounding_radius, 0.0));
        assert!(
            empty.min_y > empty.max_y,
            "an empty mesh has no vertical range"
        );
    }
}
