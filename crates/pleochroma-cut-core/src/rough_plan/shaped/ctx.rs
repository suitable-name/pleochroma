//! The model-level geometry every shaped stage shares.
//!
//! Deriving the halfspaces, the non-box planes, the solid's volume and its
//! bounding box takes a vertex enumeration of the whole rough. [`ShapedCtx`]
//! does it once per plan and is passed by reference to the grid, the DP, the
//! layout builder, the uniform pass and the refinement. For a rough with a
//! non-convex mesh it also carries the mesh, which each of them consults before
//! accepting a stone.

use std::sync::Arc;

use glam::DVec3;

use super::grid::{SHAPED_MESH_PIECE_CAP, SHAPED_PIECE_CAP, ShapedGrid, choose_shaped_grid_capped};
use crate::rough_plan::{FitMesh, PlanSettings, RoughMesh, RoughModel, ShapeError};

/// The planes of `halfspaces` (already inset by `inset_mm`) that are not one of
/// the six faces of the base box with the given `extents`.
fn filter_non_box(
    halfspaces: &[(DVec3, f64)],
    extents: [f64; 3],
    inset_mm: f64,
) -> Vec<(DVec3, f64)> {
    let box_targets = [
        (DVec3::X, extents[0] - inset_mm),
        (DVec3::NEG_X, -inset_mm),
        (DVec3::Y, extents[1] - inset_mm),
        (DVec3::NEG_Y, -inset_mm),
        (DVec3::Z, extents[2] - inset_mm),
        (DVec3::NEG_Z, -inset_mm),
    ];
    let is_box_plane = |n: DVec3, m: f64| -> bool {
        box_targets
            .iter()
            .any(|&(bn, bm)| (n - bn).length_squared() < 1e-12 && (m - bm).abs() < 1e-9)
    };
    halfspaces
        .iter()
        .copied()
        .filter(|&(n, m)| !is_box_plane(n, m))
        .collect()
}

/// The clearance in mm a stone keeps from the rough's surface and from the mesh: `skin` plus
/// `allowance`.
///
/// The one place the sum is written: [`ShapedCtx::new`] and the clipped table build both take
/// the mesh clearance from it.
#[must_use]
pub(super) fn mesh_clearance_mm(settings: &PlanSettings) -> f64 {
    settings.skin_mm + settings.allowance_mm
}

/// Geometry of one modelled rough, computed once per plan.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapedCtx {
    /// All halfspaces `(n, m)` of the model in canonical order (see
    /// [`RoughModel::canonical_halfspaces`]), inset by `skin + allowance`: the
    /// region a finished stone must lie in.
    pub usable: Vec<(DVec3, f64)>,
    /// The subset of `usable` that is not one of the six bounding-box faces of
    /// the base (cut, prism and pebble planes), in the same order.
    pub non_box: Vec<(DVec3, f64)>,
    /// Volume of the modelled solid in mm^3.
    pub model_volume: f64,
    /// Minimum corner of the solid's bounding box in the rough frame, in mm.
    pub bbox_min: [f64; 3],
    /// Extents of the solid's bounding box, in mm.
    pub bbox_extents: [f64; 3],
    /// Corner of the first sawn piece: `bbox_min` plus the skin.
    pub origin_mm: [f64; 3],
    /// The rough's non-convex mesh, `None` for a convex rough. The planes above are its
    /// convex hull (and the cuts); every placement is also checked against the mesh.
    pub mesh: Option<Arc<RoughMesh>>,
    /// `skin + allowance` in mm: the clearance a stone keeps from the mesh surface.
    pub inset_mm: f64,
    /// A cap on the piece table's entries that replaces both default caps; `None` unless a test
    /// sets it.
    #[cfg(test)]
    pub piece_cap: Option<usize>,
}

impl ShapedCtx {
    /// Measures `model` once, through [`RoughModel::solid`].
    ///
    /// The volume, bounding box and plane order are those of [`RoughModel::measure`]
    /// and do not depend on the order the model's cuts were listed in.
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError`] if the model is invalid or leaves no material, or
    /// [`ShapeError::BadInset`] if `skin + allowance` is negative or not finite.
    pub fn new(model: &RoughModel, settings: &PlanSettings) -> Result<Self, ShapeError> {
        let inset = mesh_clearance_mm(settings);
        let solid = model.solid()?;
        let usable = solid.usable_planes(inset)?;
        let non_box = filter_non_box(&usable, model.base.bounding_box_extents(), inset);
        Ok(Self {
            usable,
            non_box,
            model_volume: solid.volume_mm3,
            bbox_min: solid.bbox_min.to_array(),
            bbox_extents: solid.bbox_extents.to_array(),
            origin_mm: (solid.bbox_min + DVec3::splat(settings.skin_mm)).to_array(),
            mesh: model.mesh(),
            inset_mm: inset,
            #[cfg(test)]
            piece_cap: None,
        })
    }

    /// The unit grid this rough is planned on: the coarser mesh cap
    /// ([`SHAPED_MESH_PIECE_CAP`]) when the rough has a mesh, the plain cap otherwise
    /// (bitwise [`choose_shaped_grid_at`]). The core's plan and the application's driver
    /// both call this, so they can never disagree about the grid.
    #[must_use]
    pub fn choose_grid(&self, settings: &PlanSettings) -> ShapedGrid {
        let cap = if self.mesh.is_some() {
            SHAPED_MESH_PIECE_CAP
        } else {
            SHAPED_PIECE_CAP
        };
        #[cfg(test)]
        let cap = self.piece_cap.unwrap_or(cap);
        choose_shaped_grid_capped(self.bbox_min, self.bbox_extents, settings, cap)
    }

    /// The mesh with its clearance for the fit and the piece checks, `None` for a convex
    /// rough.
    #[must_use]
    pub fn fit_mesh(&self) -> Option<FitMesh<'_>> {
        self.mesh.as_deref().map(|mesh| FitMesh {
            mesh,
            inset_mm: self.inset_mm,
        })
    }
}
