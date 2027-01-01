//! The design measuring rule: a design's facet planes (or its angle-table geometry) measured into
//! the cached extents and convex hull the Rough Planner fits.
//!
//! # The measuring rule
//!
//! - A design file's planes are the preform's own planes FIRST, then the facet planes. The
//!   default preform is a generous cylinder, so a schedule that does not close on its own would
//!   measure as a fat, inflated blob. So only `planes[preform_plane_count..]` (the facet planes
//!   alone) are measured. If they close, the design is stored as
//!   [`SolidExtentsSource::DesignFile`] along with its convex hull vertices; if not, it relies
//!   on its preform to close and is stored as [`SolidExtentsSource::Unbounded`] with no extents
//!   or hull.
//! - A design with concave tiers (curved-tool cuts) is measured from its CARVED mesh
//!   (`build_solid_mesh_geom(..)`): `volume` is the carved volume, and the carved mesh's
//!   vertices are reduced to their convex hull (`shape::hull::design_outline`), which gives the
//!   stored hull corners and the caliper extents. The tools only remove material, so the
//!   carved outline is never larger than the flat one: a tool that removes an outline vertex
//!   lets the planner place the stone tighter, while a groove inside the outline changes
//!   nothing. Only the hull corners are stored, never the raw mesh vertices, so the fit stage
//!   is as fast as for a planar design. The tools are resolved against the facet stone
//!   (`Design::facet_geometry_from_solved`), so the preform never moves them. Tools that
//!   remove the whole stone leave nothing to measure, like a design that does not close. A
//!   design without tools is measured from the flat facet planes alone, bit for bit as
//!   `measure_solid_with_vertices` gives them.
//! - A design whose concave tiers cannot be resolved reports that as
//!   [`MeasuringPlanes::concave_error`] and is not measured: planning it as a flat stone would
//!   overstate its yield and carat.
//! - The angle-table fallback's planes are synthetic, so they are measured as they are and
//!   stored as [`SolidExtentsSource::AngleTable`] with no hull; the planner excludes them. (The
//!   angle table has no concave rows.)

use crate::{
    design::{AlignedMasts, Design},
    optimize::objective::to_gpu_planes,
    rough_plan::shape::hull::design_outline,
};
use glam::DVec3;
use pleochroma::geometry::{
    GpuFacetPlane,
    meet_solver::SolvedTier,
    stone_metrics::{
        SolidIncompleteReason, SolidMetrics, SolidStatus, build_solid_mesh_geom,
        measure_solid_with_vertices_checked, mesh_volume,
    },
    tool::ToolPrimitive,
};
use pleochroma_vault::model::{
    solid_extents::{SolidExtents, SolidExtentsSource, StoredSolidExtents},
    solid_hull::SolidHull,
};

/// One design's measurement: the cache row stored for it and its convex hull, when its facet
/// planes close.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DesignMeasure {
    /// The row stored in the extents cache.
    pub stored: StoredSolidExtents,
    /// The convex hull vertices the fit places, in model units, design frame; `None` without a
    /// closed facet stone.
    pub hull: Option<SolidHull>,
}

/// The measuring rule's inputs from a solved design: its planes, how many of them are the
/// preform's, its concave tools on the facet stone and why those tools did not resolve, if they
/// did not.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasuringPlanes {
    /// The design's planes in the tracer's `n . x + d <= 0` convention, the preform's first.
    pub planes: Vec<GpuFacetPlane>,
    /// How many of the leading [`Self::planes`] are the preform's (the rest are the facets).
    pub preform_plane_count: usize,
    /// The concave tiers resolved to tool primitives on the facet stone; empty for a planar
    /// design and when [`Self::concave_error`] is set.
    pub tools: Vec<ToolPrimitive>,
    /// Why the design's concave tiers could not be resolved, when they could not.
    pub concave_error: Option<String>,
}

/// A design solved once: its masts, its exact planes and what the measuring rule takes from them.
#[derive(Debug, Clone)]
pub struct SolvedArrangement {
    /// The solved tiers, one per tier of the design.
    pub solved: Vec<SolvedTier>,
    /// `n . x <= m`, the preform's planes first.
    pub halfspaces: Vec<(DVec3, f64)>,
    /// What the measuring rule takes from them.
    pub measuring: MeasuringPlanes,
}

/// The planes the measuring rule takes from `design` (see [`MeasuringPlanes`]).
///
/// # Errors
///
/// The errors of [`solved_arrangement`].
pub fn measuring_planes(design: &Design) -> Result<MeasuringPlanes, String> {
    solved_arrangement(design).map(|arrangement| arrangement.measuring)
}

/// Solves `design` and takes the measuring rule's planes from the solve (see
/// [`SolvedArrangement`]).
///
/// # Errors
///
/// Returns the message for a design whose cutting instructions do not solve or whose planes are
/// refused by the tracer's typed plane entry.
pub fn solved_arrangement(design: &Design) -> Result<SolvedArrangement, String> {
    let solved = design
        .solve()
        .map_err(|e| format!("its cutting instructions do not solve: {e}"))?;
    // `Design::planes` is `solve` then `planes_from_aligned`; solving once here lets the
    // concave tools reuse the masts.
    let masts = AlignedMasts::try_new(design, &solved)
        .map_err(|e| format!("its cutting instructions do not solve: {e}"))?;
    let halfspaces = design.planes_from_aligned(&masts);
    // Without concave tiers there is nothing to resolve.
    let (tools, concave_error) = if design.concave_tiers.is_empty() {
        (Vec::new(), None)
    } else {
        match design.facet_geometry_from_solved(&solved) {
            Ok((_, tools)) => (tools, None),
            Err(e) => (Vec::new(), Some(e.to_string())),
        }
    };
    // Same sign flip as `state::design_to_gpu_planes`: `planes()` is `n . x <= m`, the
    // tracer's plane is `n . x + d <= 0`. All or none: a plane the typed entry refuses is a
    // load error.
    let planes = to_gpu_planes(&halfspaces);
    if planes.len() != halfspaces.len() {
        let error = GpuFacetPlane::try_from_halfspaces_f64(&halfspaces)
            .err()
            .map_or_else(|| "a plane was refused".to_string(), |e| e.to_string());
        return Err(format!(
            "its cutting instructions give an invalid facet plane: {error}"
        ));
    }
    let measuring = MeasuringPlanes {
        planes,
        // `planes_offset` (what `planes()` prepends) returns the same count as `planes()`;
        // only the +Y/-Y offsets differ.
        preform_plane_count: design.preform.plane_count(),
        tools,
        concave_error,
    };
    Ok(SolvedArrangement {
        solved,
        halfspaces,
        measuring,
    })
}

/// `metrics` as the stored extents, or `None` if any figure is unusable.
#[must_use]
pub fn extents_of(metrics: &SolidMetrics) -> Option<SolidExtents> {
    let extents = SolidExtents {
        width_caliper: metrics.width_caliper,
        length_caliper: metrics.length_caliper,
        width_axis: metrics.width_axis,
        length_axis: metrics.length_axis,
        height: metrics.total_height,
        volume: metrics.volume,
    };
    [
        extents.width_caliper,
        extents.length_caliper,
        extents.width_axis,
        extents.length_axis,
        extents.height,
        extents.volume,
    ]
    .iter()
    .all(|v| v.is_finite() && *v > 0.0)
    .then_some(extents)
}

/// The volume and carved mesh corners of the stone bounded by `facets` after `tools` cut it.
///
/// `None` when the carved stone is not a closed solid (the tools removed all of it). Without
/// tools this is not consulted, so a planar design keeps the figures
/// `measure_solid_with_vertices_checked` gave it, bit for bit.
///
/// # Errors
///
/// Returns the reconstruction's incomplete reason.
pub fn carved_stone(
    status: SolidStatus,
) -> Result<Option<(f64, Vec<DVec3>)>, SolidIncompleteReason> {
    match status {
        SolidStatus::Closed(mesh) => {
            let corners = mesh
                .rings
                .iter()
                .flat_map(|(_, ring)| ring.iter().copied())
                .collect();
            Ok(Some((mesh_volume(&mesh), corners)))
        }
        SolidStatus::Incomplete { reason } => Err(reason),
        SolidStatus::Unbounded { .. } | SolidStatus::Degenerate { .. } => Ok(None),
    }
}

/// `metrics` and `verts` of the flat facet stone, replaced by the carved stone's.
///
/// The figures are the volume of the carved solid and the width, length and height of the
/// convex hull of its vertices (a tool that removes a vertex setting the outline makes the
/// stone smaller, so the planner may place it tighter). `verts` becomes that hull's corners,
/// the only points the fit stage sees. `None` when the tools remove the whole stone. Unchanged
/// without tools. If the carved vertices have no hull the flat outline is kept: it is the
/// larger one, so a planned stone still fits.
///
/// # Errors
///
/// Returns the reconstruction's incomplete reason.
pub fn carve(
    metrics: SolidMetrics,
    verts: Vec<DVec3>,
    facets: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
) -> Result<Option<(SolidMetrics, Vec<DVec3>)>, SolidIncompleteReason> {
    if tools.is_empty() {
        return Ok(Some((metrics, verts)));
    }
    let Some((volume, mesh_corners)) = carved_stone(build_solid_mesh_geom(facets, tools))? else {
        return Ok(None);
    };
    let Some(outline) = design_outline(&mesh_corners) else {
        return Ok(Some((SolidMetrics { volume, ..metrics }, verts)));
    };
    let extents = outline.extents;
    let carved = SolidMetrics {
        volume,
        width_caliper: extents.width_caliper,
        length_caliper: extents.length_caliper,
        width_axis: extents.width_axis,
        length_axis: extents.length_axis,
        total_height: extents.height,
        vertex_count: outline.corners.len(),
        ..metrics
    };
    Ok(Some((carved, outline.corners)))
}

/// Measures `planes` (in the tracer's `n . x + d <= 0` convention) that came from `source`.
///
/// The first `preform_plane_count` of a design file's planes are its preform and are left
/// out. `tools` are the design's concave tools on the facet stone (empty for a planar one
/// or the angle table); they reduce the volume only.
///
/// A [`SolidExtentsSource::Unbounded`] source measures nothing and answers an unusable row.
///
/// # Errors
///
/// Returns the reconstruction's incomplete reason.
pub fn measure_planes(
    source: SolidExtentsSource,
    preform_plane_count: usize,
    planes: &[GpuFacetPlane],
    tools: &[ToolPrimitive],
) -> Result<DesignMeasure, SolidIncompleteReason> {
    let halfspaces: Vec<_> = planes
        .iter()
        .copied()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect();

    let stored = match source {
        SolidExtentsSource::AngleTable => {
            let measured = measure_solid_with_vertices_checked(&halfspaces)?;
            let extents = measured.as_ref().and_then(|(m, _)| extents_of(m));
            DesignMeasure {
                stored: StoredSolidExtents {
                    extents,
                    source: SolidExtentsSource::AngleTable,
                },
                hull: None,
            }
        }
        SolidExtentsSource::DesignFile => {
            let start = preform_plane_count.min(halfspaces.len());
            let facets = &halfspaces[start..];
            // `None` when the facets do not close or the tools remove everything.
            let measured = match measure_solid_with_vertices_checked(facets)? {
                Some((metrics, verts)) => carve(metrics, verts, facets, tools)?,
                None => None,
            };
            match measured {
                Some((metrics, verts)) => {
                    let extents = extents_of(&metrics);
                    // f32 is the hull storage precision.
                    let vertices = verts.into_iter().map(|v| v.as_vec3().to_array()).collect();
                    let hull = SolidHull { vertices };
                    DesignMeasure {
                        stored: StoredSolidExtents {
                            extents,
                            source: SolidExtentsSource::DesignFile,
                        },
                        hull: Some(hull),
                    }
                }
                None => DesignMeasure {
                    stored: StoredSolidExtents {
                        extents: None,
                        source: SolidExtentsSource::Unbounded,
                    },
                    hull: None,
                },
            }
        }
        SolidExtentsSource::Unbounded => DesignMeasure {
            stored: StoredSolidExtents {
                extents: None,
                source: SolidExtentsSource::Unbounded,
            },
            hull: None,
        },
    };
    Ok(stored)
}

#[cfg(test)]
mod tests;
