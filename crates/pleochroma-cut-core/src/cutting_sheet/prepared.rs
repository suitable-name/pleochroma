//! One export's drawing geometry, dimensions and cutting instructions.

use super::CuttingSheet;
use crate::{
    crystal_axis::CrystalOrientation,
    design::{
        ConcaveResolveError, Design, DesignPlanes, SolveMismatch, ToolPlacements,
        girdle_level::GirdleLevel,
    },
    material::MaterialLookup,
};
use glam::DVec3;
use pleochroma::{
    geometry::{
        meet_solver::SolvedTier,
        stone_metrics::{
            SolidMesh, SolidMetrics, SolidStatus, StoneProportions,
            build_solid_mesh_and_measure_with_vertices_owned,
            build_solid_mesh_geom_from_flat_with_volume,
        },
    },
    optics::materials::GemMaterial,
};
use pleochroma_formats::asc::AscSchedule;

/// The geometry for all views of a design. Inspect the mesh result before drawing.
#[derive(Debug)]
pub struct PreparedDrawing {
    /// The planes in mesh order, including their provenance for facet labels.
    pub planes: DesignPlanes,
    /// The drawing mesh, `Ok(None)` for a planar stone that does not close or an
    /// empty carve, or the reason reconstruction or tool placement failed.
    pub mesh: Result<Option<SolidMesh>, ConcaveResolveError>,
    /// Concave tier and placement of each tool facet, in mesh order.
    pub placements: ToolPlacements,
}

/// A cutting sheet and the stone it describes, prepared together for one export.
///
/// When the stone cannot be drawn, the caller can still print the instructions with
/// a notice. A failed carve never supplies the flat stone's dimensions or weight.
#[derive(Debug)]
pub struct PreparedSheet {
    /// Header, orientation and rows, with depths at the scale below.
    pub sheet: CuttingSheet,
    /// The same drawing used for standalone images.
    pub drawing: PreparedDrawing,
    /// Flat extents and finished volume. A bare preform has no finished figures.
    pub finished: Option<SolidMetrics>,
    /// Proportions of the flat facets before any tools cut the stone.
    pub proportions: Option<StoneProportions>,
    /// Girdle line of the flat stone, shared with the cutting instructions.
    pub level: Option<GirdleLevel>,
    /// Scale anchored to the rotating-caliper width.
    pub mm_per_unit: Option<f64>,
    /// Weight estimate from the finished volume and the selected material.
    pub carat_weight: Option<f64>,
}

/// The arrangement before carving. Retain the distinct vertices for tool support
/// and the planar mesh for both the cutting walk and the carve.
struct FlatStone {
    planes: DesignPlanes,
    halfspaces: Vec<(DVec3, f64)>,
    status: SolidStatus,
    measured: Option<(SolidMetrics, Vec<DVec3>)>,
}

impl FlatStone {
    /// The sheet also needs the schedule for the cutting walk.
    fn build(design: &Design, solved: &[SolvedTier]) -> Result<(Self, AscSchedule), SolveMismatch> {
        let schedule = design.try_geometry_schedule_from_solved(solved)?;
        let planes = design.planes_with_provenance_from_schedule(&schedule);
        let halfspaces = planes.halfspaces();
        let (status, measured) =
            build_solid_mesh_and_measure_with_vertices_owned(&halfspaces, planes.preform_count());
        let flat = Self {
            planes,
            halfspaces,
            status,
            measured,
        };
        Ok((flat, schedule))
    }

    /// Keep a typed failure alongside the plane list so the caller can still
    /// print the row instructions with a notice.
    fn finish(self, design: &Design) -> (PreparedDrawing, Option<SolidMetrics>) {
        let resolved = design.concave_tools_in(&self.status, self.measured.as_ref());
        let (mesh, placements, volume) = match resolved {
            Ok((tools, placements)) => {
                let (status, volume) = match self.status {
                    SolidStatus::Closed(mesh) if !tools.is_empty() => {
                        build_solid_mesh_geom_from_flat_with_volume(&self.halfspaces, &tools, &mesh)
                    }
                    other => (
                        other,
                        self.measured.as_ref().map(|(metrics, _)| metrics.volume),
                    ),
                };
                (sheet_mesh(status), placements, volume)
            }
            Err(error) => (Err(error), Vec::new(), None),
        };
        let finished = match (self.measured, volume) {
            (Some((flat, _)), Some(volume))
                if !design.tiers.is_empty() || !design.concave_tiers.is_empty() =>
            {
                Some(SolidMetrics { volume, ..flat })
            }
            _ => None,
        };
        let drawing = PreparedDrawing {
            planes: self.planes,
            mesh,
            placements,
        };
        (drawing, finished)
    }
}

impl Design {
    /// Prepare the geometry for a standalone drawing without a cutting walk or rows.
    ///
    /// # Errors
    ///
    /// [`SolveMismatch`] when there is not one solved mast per flat tier.
    /// Geometry failures travel in [`PreparedDrawing::mesh`].
    pub fn prepare_drawing(&self, solved: &[SolvedTier]) -> Result<PreparedDrawing, SolveMismatch> {
        let (flat, _) = FlatStone::build(self, solved)?;
        Ok(flat.finish(self).0)
    }

    /// Prepare a cutting sheet and its drawings from the same solved stone.
    ///
    /// The flat arrangement supplies the drawing mesh, metrics, support vertices
    /// for the tools, and the contacts and girdle line for the meet instructions.
    /// Only distinct earlier stages of cutting need their own solids. When tools
    /// are present the drawing mesh is carved once and supplies the finished volume.
    ///
    /// `custom` and `stored_default` supply the optical data and orientation as in
    /// [`Self::try_cutting_sheet_with_default`]. The carat estimate uses `catalogue`
    /// and respects the design's specific-gravity override.
    ///
    /// # Errors
    ///
    /// [`SolveMismatch`] when there is not one solved mast per flat tier.
    /// Geometry failures travel with the rows in [`PreparedDrawing::mesh`].
    pub fn prepare_cutting_sheet(
        &self,
        solved: &[SolvedTier],
        custom: &[GemMaterial],
        stored_default: Option<CrystalOrientation>,
        catalogue: &dyn MaterialLookup,
    ) -> Result<PreparedSheet, SolveMismatch> {
        let (flat, schedule) = FlatStone::build(self, solved)?;
        let mut level = None;
        let mut proportions = None;
        let mut meets = None;
        // A tool-only design can have a carved volume. Its rough's walls and
        // top face do not describe an authored girdle or table.
        if !self.tiers.is_empty()
            && let SolidStatus::Closed(mesh) = &flat.status
        {
            if let Some((metrics, _)) = &flat.measured {
                level = self.girdle_level_in(solved, &flat.halfspaces, mesh, metrics);
                proportions = Some(StoneProportions::from_solid(
                    metrics,
                    mesh,
                    &flat.halfspaces,
                ));
            }
            if self.sheet_needs_meets() {
                meets = Some(self.cut_meets_in(
                    &flat.halfspaces,
                    &flat.planes,
                    schedule,
                    mesh,
                    level.as_ref(),
                ));
            }
        }

        let (drawing, finished) = flat.finish(self);
        if finished.is_none() {
            proportions = None;
            level = None;
        }
        let (mm_per_unit, carat_weight) =
            self.scale_and_carat_from_metrics(finished.as_ref(), catalogue);
        let sheet = self.sheet_from_figures(
            solved,
            custom,
            stored_default,
            mm_per_unit,
            carat_weight,
            meets.as_ref(),
        );
        Ok(PreparedSheet {
            sheet,
            drawing,
            finished,
            proportions,
            level,
            mm_per_unit,
            carat_weight,
        })
    }
}

/// Preserve the distinction between an open stone and a reconstruction refusal.
fn sheet_mesh(status: SolidStatus) -> Result<Option<SolidMesh>, ConcaveResolveError> {
    match status {
        SolidStatus::Closed(mesh) => Ok(Some(mesh)),
        SolidStatus::Incomplete { reason } => Err(ConcaveResolveError::Incomplete(reason)),
        SolidStatus::Degenerate { .. } | SolidStatus::Unbounded { .. } => Ok(None),
    }
}
