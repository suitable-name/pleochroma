//! The mesh of one catalogue design as the planner places it: in the caliper frame,
//! centred on its bounding box, in the design's own model units.
//!
//! The rotation and the centring are exactly those the planner applies to a design's
//! cached hull (the same caliper-frame helpers), so a stone drawn from this mesh at a plan's
//! pose is the stone the plan measured.

use glam::DVec3;
use pleochroma::geometry::{
    stone_metrics::{SolidStatus, build_solid_mesh_geom},
    tool::ToolPrimitive,
};
use pleochroma_cut_core::rough_plan::{
    DesignPlacement,
    candidates::{rotate_into_caliper_frame, to_caliper_frame},
    shape::hull::design_outline,
};
use pleochroma_solid::raster::{simplified_edge_flags, simplify_ring};
use std::sync::Arc;

/// One face of a design: a flat facet, or one piece of a facet or tool surface.
///
/// On a concave design a facet or a tool's curved surface is cut into several pieces, each a
/// polygon with its own normal.
#[derive(Debug, Clone)]
pub struct DesignFacet {
    /// The outward unit normal.
    pub normal: DVec3,
    /// The face polygon's corners, in order.
    pub ring: Vec<DVec3>,
    /// Whether the edge from `ring[i]` to `ring[i + 1]` (cyclic) is drawn.
    ///
    /// `None` draws every edge, as a flat design does; a concave design hides the seams where
    /// one facet or tool surface is cut into several pieces.
    pub edge_drawn: Option<Vec<bool>>,
}

impl DesignFacet {
    /// A facet whose every edge is drawn.
    #[must_use]
    pub const fn new(normal: DVec3, ring: Vec<DVec3>) -> Self {
        Self {
            normal,
            ring,
            edge_drawn: None,
        }
    }
}

/// A design's faces in the caliper frame, centred on the bounding box.
///
/// The frame is x = caliper width, y = up, z = caliper length.
#[derive(Debug, Clone)]
pub struct DesignMesh {
    /// The faces that have a polygon.
    pub facets: Vec<DesignFacet>,
}

impl DesignMesh {
    /// The mesh's extent along x, the caliper width, in model units (`0` without faces).
    #[must_use]
    pub fn caliper_width(&self) -> f64 {
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for facet in &self.facets {
            for point in &facet.ring {
                low = low.min(point.x);
                high = high.max(point.x);
            }
        }
        if high >= low { high - low } else { 0.0 }
    }

    /// The mesh's extent along y, the stone's height from table to culet, in model units (`0`
    /// without faces).
    #[must_use]
    pub fn caliper_height(&self) -> f64 {
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for facet in &self.facets {
            for point in &facet.ring {
                low = low.min(point.y);
                high = high.max(point.y);
            }
        }
        if high >= low { high - low } else { 0.0 }
    }
}

/// Why a design has no mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshMiss {
    /// The library has no such design any more.
    Gone,
    /// The design could not be read, or its planes do not close into a solid.
    Unreadable,
}

/// Where a stone's design mesh comes from.
pub trait MeshSource {
    /// The mesh of design `entry_id`, or why there is none.
    ///
    /// # Errors
    ///
    /// Returns [`MeshMiss::Gone`] for a design the library no longer holds and
    /// [`MeshMiss::Unreadable`] for one that cannot be read or solved.
    fn mesh(&self, entry_id: i64) -> Result<Arc<DesignMesh>, MeshMiss>;
}

/// A face ring reduced to its true corners, with each corner's outgoing edge flag.
///
/// `visible` is the mesh's per-segment flags of `ring` (`SolidMesh::edge_visible`), or `None`
/// for a mesh that draws every edge. Both steps are the solid crate's own
/// (`pleochroma_solid::raster::simplify_ring` and `simplified_edge_flags`), so a seam keeps
/// its hidden flag exactly as the solid view treats it.
#[must_use]
pub fn simplified_face(
    ring: &[DVec3],
    visible: Option<&[bool]>,
) -> (Vec<DVec3>, Option<Vec<bool>>) {
    let mut scratch = Vec::new();
    let mut corners = Vec::new();
    simplify_ring(ring, visible.unwrap_or(&[]), &mut scratch, &mut corners);
    let flags = visible.map(|segments| simplified_edge_flags(ring, &corners, segments));
    (corners, flags)
}

/// The centre of the bounding box of `corners` turned into the caliper frame of
/// `width_dir`.
fn caliper_centre(corners: &[[f64; 3]], width_dir: [f64; 2]) -> DVec3 {
    let mut low = DVec3::splat(f64::INFINITY);
    let mut high = DVec3::splat(f64::NEG_INFINITY);
    for &corner in corners {
        let turned = DVec3::from_array(to_caliper_frame(corner, width_dir));
        low = low.min(turned);
        high = high.max(turned);
    }
    (low + high) * 0.5
}

/// Builds the mesh of the stone bound by `planes` minus the concave `tools`.
///
/// The mesh is in the caliper frame (`planes` are `n . p <= m`). `None` when the planes do
/// not close into a solid or the outline has no width.
///
/// The frame comes from the planner's own hull preparation, applied to the stone's hull
/// corners rounded to `f32` like the cached hull the planner works on: tied caliper widths
/// then pick the same direction as the plan did, so the stone is drawn turned as it was
/// planned. Those corners are the ring corners of a planar design, and the convex hull of the
/// carved mesh for a design with tools (the hull the plan fitted). The centre is that of the
/// exact corners in that frame.
///
/// A concave mesh has several polygons per facet and rings that belong to a tool, so each
/// ring takes its own normal from `piece_normals`, and the seam edges `edge_visible` hides
/// are not drawn. Without tools this is the planar mesh exactly.
#[must_use]
pub fn design_mesh_from_planes(
    planes: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
) -> Option<DesignMesh> {
    let (mesh, _) = solve_design(planes, tools)?;
    (!mesh.facets.is_empty()).then_some(mesh)
}

/// The mesh of the design and its placement, from one solve of the same planes and tools.
///
/// The placement is the caliper turn and centre the mesh was built with, so the two can
/// never disagree and nothing is solved a second time for the placement. `None` when the
/// planes do not close into a solid or the outline has no width; the mesh may have no
/// facets.
#[must_use]
pub fn solve_design(
    planes: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
) -> Option<(DesignMesh, DesignPlacement)> {
    let SolidStatus::Closed(mesh) = build_solid_mesh_geom(planes, tools) else {
        return None;
    };
    let corners_of = |mesh: &pleochroma::geometry::stone_metrics::SolidMesh| -> Vec<[f64; 3]> {
        mesh.rings
            .iter()
            .flat_map(|(_, ring)| ring.iter().map(DVec3::to_array))
            .collect()
    };
    let mesh_corners = corners_of(&mesh);
    // The planner measures a design with tools from the convex hull of its carved mesh,
    // so the frame and the centre come from the same corners. Without tools every
    // ring corner is used.
    let corners = if tools.is_empty() {
        mesh_corners
    } else {
        let points: Vec<DVec3> = mesh_corners
            .iter()
            .copied()
            .map(DVec3::from_array)
            .collect();
        design_outline(&points).map_or(mesh_corners, |outline| {
            outline.corners.iter().map(DVec3::to_array).collect()
        })
    };
    // The corners are deliberately rounded to f32, the storage precision of the design.
    let stored: Vec<[f64; 3]> = corners
        .iter()
        .map(|corner| corner.map(|c| f64::from(pleochroma::cast::f64_to_f32(c))))
        .collect();
    let width_dir = rotate_into_caliper_frame(&stored)?.width_dir;
    let centre = caliper_centre(&corners, width_dir);
    let to_caliper = |v: DVec3| DVec3::from_array(to_caliper_frame(v.to_array(), width_dir));

    let facets: Vec<DesignFacet> = mesh
        .rings
        .iter()
        .enumerate()
        .filter_map(|(index, (id, ring))| {
            let normal = match &mesh.piece_normals {
                // Tool-piece normals come from the kernel's f32 `outward_normal`, so
                // they are unit only to ~1e-7; renormalise in f64. Flat designs
                // (`None`) keep their plane normals bit for bit.
                Some(normals) => normals.get(index)?.normalize(),
                None => planes.get(*id)?.0,
            };
            let ring: Vec<DVec3> = ring.iter().map(|&p| to_caliper(p) - centre).collect();
            let visible = mesh
                .edge_visible
                .as_ref()
                .map(|flags| flags.get(index).map_or(&[][..], Vec::as_slice));
            let (corners, edge_drawn) = simplified_face(&ring, visible);
            if corners.len() < 3 {
                return None;
            }
            Some(DesignFacet {
                normal: to_caliper(normal),
                ring: corners,
                edge_drawn,
            })
        })
        .collect();
    let placement = DesignPlacement {
        width_dir,
        centre_units: centre.to_array(),
    };
    Some((DesignMesh { facets }, placement))
}

#[cfg(test)]
mod tests;
