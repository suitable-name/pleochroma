//! Rough Planner jobs on the planner lane's Worker: rough readout, mesh import, scaling,
//! inclusions added or removed, the plan search, design meshes and stone re-fits.
//!
//! [`RoughJob`] is the payload of [`SolveRequest::RoughPlanner`](super::SolveRequest::RoughPlanner)
//! and [`RoughAnswer`] its
//! [`SolveResponse::RoughPlanner`](super::SolveResponse::RoughPlanner) answer. The page sends
//! them under [`RoughJob::key`] through the planner lane (`crate::jobs`), which runs one job
//! at a time and queues the rest. A plan holds the lane; readouts, imports, scaling, design
//! meshes, inclusion edits and re-fits wait their turn, and a newer one of the same kind
//! replaces the waiting one.
//!
//! The work is the desktop's own, in `pleochroma-cut-core`: `readout::evaluate` for a
//! readout, `mesh_io` for an import, `readout::scaled_model` for Fit to Weight,
//! `mesh_io::add_inclusion` / `remove_inclusion` for an inclusion edit, the plan job
//! (`rough_plan::job`) for a plan and a re-fit, and the editor's `view::design_mesh` for the
//! planned stones' meshes. A plan measures the files the page sent
//! ([`DesignSource::Files`]) in the Worker and answers the fresh measurements for the page's
//! cache. Every request reports progress through [`SolveHooks::on_job`]; a plan stops
//! gracefully through [`SolveHooks::cancel`], and its time limit runs on the Worker's clock
//! ([`SolveHooks::now_ms`]).
//!
//! [`SolveHooks::on_job`]: super::SolveHooks::on_job
//! [`SolveHooks::cancel`]: super::SolveHooks::cancel
//! [`SolveHooks::now_ms`]: super::SolveHooks::now_ms

use pleochroma::{geometry::stone_metrics::SolidMesh, optics::materials::GemMaterial};
use pleochroma_cut_core::rough_plan::{
    PlacedStone, PlanSettings, RoughModel,
    job::{DesignKit, JobRun, PlanJob},
    measure::DesignMeasure,
    mesh_io::{MeshUnit, Placement, ScanImport},
    readout::{Readout, ReadoutRequest},
};
use pleochroma_editor::rough_planner::{
    axis::{landing::Refitted, notes::StoneKey},
    metrics::{MeasuredRough, PieceBox},
};
use pleochroma_vault::model::file::AttachedFile;
use serde::{Deserialize, Serialize};

use crate::jobs::JobKey;

mod handle;
#[cfg(test)]
mod tests;

pub use handle::{handle, handle_ref, measure_files};

/// What one Rough Planner job asks the planner Worker to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RoughJob {
    /// The live geometry of an edited rough (`readout::evaluate`).
    Readout(ReadoutRequest),
    /// A mesh file's bytes (OBJ, STL or PLY) read in `unit`; with `inclusion_of` the mesh is
    /// an inclusion of that rough instead of a rough of its own.
    ImportMesh {
        /// The file's bytes.
        bytes: Vec<u8>,
        /// The unit the file's numbers are in.
        unit: MeshUnit,
        /// The rough the mesh is an inclusion of, `None` for a rough.
        inclusion_of: Option<RoughModel>,
    },
    /// Fit to Weight: `model` with every length multiplied by `factor`.
    Scale {
        /// The rough to scale.
        model: RoughModel,
        /// The factor every length is multiplied by.
        factor: f64,
    },
    /// A plan search over the rough with its designs.
    Plan(Box<PlanRequest>),
    /// The meshes of a plan's designs, in the caliper frame the planner places them in.
    DesignMeshes {
        /// The designs, by id, with their files; a cached measurement gives no mesh.
        designs: Vec<(i64, DesignSource)>,
    },
    /// An inclusion added to or removed from `model` on the planner Worker: the file read,
    /// placed and checked, then `add_inclusion` (or `remove_inclusion`) on `model`.
    EditInclusion {
        /// The rough whose inclusions change.
        model: RoughModel,
        /// The change to make.
        edit: InclusionEdit,
    },
    /// One stone of a layout fitted again into its piece.
    Refit {
        /// The design and its convex outline.
        kit: Box<DesignKit>,
        /// The rough the layout was planned on.
        model: RoughModel,
        /// The plan's settings.
        settings: PlanSettings,
        /// The stone to fit again.
        stone: Box<PlacedStone>,
        /// The table assignment to fit under, or `None` for the best the design's rule
        /// allows.
        orient: Option<usize>,
        /// The stone the job is for; it names the job and does not change the fit.
        place: StoneKey,
    },
    /// The planner measurements of designs, by id, from their files.
    Measure {
        /// The designs to measure.
        designs: Vec<(i64, Vec<AttachedFile>)>,
    },
    /// The volumes of a planned rough and its pieces, for the fill figures.
    MeasureRough {
        /// The rough the layouts were planned on.
        model: RoughModel,
        /// The pieces to measure.
        pieces: Vec<PieceBox>,
    },
}

/// One change to a rough's inclusions, run on the planner Worker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InclusionEdit {
    /// Add the mesh file `bytes` (OBJ, STL or PLY), its numbers in `unit`, placed by the centre
    /// at `placement`, kept `margin_mm` from every stone.
    AddMesh {
        /// The file's bytes.
        bytes: Vec<u8>,
        /// The unit the file's numbers are in.
        unit: MeshUnit,
        /// Where the inclusion's centre goes; ignored for an imported mesh rough, whose
        /// inclusion shares its file's coordinates.
        placement: Placement,
        /// How far stones keep away from the inclusion, in mm.
        margin_mm: f64,
    },
    /// Add a typed sphere, ellipsoid or box: `kind` is the index of
    /// `mesh_io::InclusionKind::ALL`, `sizes` the typed sizes in mm, `placement` the centre.
    AddPrimitive {
        /// The index of `mesh_io::InclusionKind::ALL`.
        kind: i32,
        /// The typed sizes: a sphere reads the first (its diameter); a box and an ellipsoid
        /// read all three.
        sizes: [String; 3],
        /// Where the inclusion's centre goes.
        placement: Placement,
        /// How far stones keep away from the inclusion, in mm.
        margin_mm: f64,
    },
    /// Remove the inclusion `index` (0-based, in the order added).
    Remove {
        /// The inclusion's index.
        index: usize,
    },
}

/// Where the design at one id of a job comes from: its cached measurement or its design files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DesignSource {
    /// The page's cached measurement of the design: enough to plan with (extents and convex
    /// hull), not to draw it.
    Measured(DesignMeasure),
    /// The entry's files; the Worker measures the design from them.
    Files(Vec<AttachedFile>),
}

/// A plan job's inputs: the core plan job, the designs it plans with, the material and the
/// time limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanRequest {
    /// The rough, settings, locked stones, material name and candidate ids.
    pub job: PlanJob,
    /// The designs by id, in the order the page sent them; a `Files` source is measured in
    /// the Worker, in that order.
    pub designs: Vec<(i64, DesignSource)>,
    /// The picked material, `None` when the rough has none (the plan then runs without
    /// crystal axis rules).
    pub material: Option<GemMaterial>,
    /// The plan time limit in seconds, `None` for none; the limit runs on the Worker's
    /// clock.
    pub time_limit_secs: Option<f64>,
}

/// What one Rough Planner job answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RoughAnswer {
    /// A rough's readout, or why the model is invalid.
    Readout(Result<Readout, String>),
    /// An imported mesh (or inclusion), or why it is refused.
    Imported(Result<ScanImport, String>),
    /// The scaled rough, or why it cannot be scaled.
    Scaled(Result<RoughModel, String>),
    /// A plan search's answer: the run or why it could not run, the time it took on the
    /// Worker's clock, and the measurements made fresh from the files sent.
    Planned {
        /// The core plan job's run, or its refusal message.
        run: Result<JobRun, String>,
        /// How long the job took, in milliseconds on the Worker's clock.
        elapsed_ms: f64,
        /// The measurements made fresh from the files sent, in the order sent, for the
        /// page's cache.
        fresh: Vec<(i64, DesignMeasure)>,
    },
    /// The meshes of the designs, by id in the order asked; `None` for a design with no
    /// mesh.
    Meshes(Vec<(i64, Option<SolidMesh>)>),
    /// The rough with its inclusions edited, or why the edit was refused.
    InclusionEdited(Result<RoughModel, String>),
    /// The refitted stone with the volume of its rough, `None` when no stone of the design
    /// fits the piece. The volume is measured only for a stone that was found.
    Refitted(Option<Refitted>),
    /// The measurements of a [`RoughJob::Measure`], in the order sent.
    Measured(Vec<(i64, DesignMeasure)>),
    /// The answer of a [`RoughJob::MeasureRough`], `None` when the rough is no valid solid.
    RoughMeasured(Option<MeasuredRough>),
}

impl RoughJob {
    /// The page job key of this request: the planner lane runs it, where a newer job of the
    /// same kind replaces a waiting one.
    #[must_use]
    pub const fn key(&self) -> JobKey {
        match self {
            Self::Readout(_) => JobKey::RoughReadout,
            Self::ImportMesh { .. } | Self::EditInclusion { .. } => JobKey::RoughImport,
            Self::Scale { .. } => JobKey::RoughScale,
            Self::Plan(_) => JobKey::RoughPlan,
            Self::DesignMeshes { .. } => JobKey::RoughMeshes,
            Self::Refit { place, .. } => JobKey::RoughRefit { stone: *place },
            Self::Measure { .. } => JobKey::RoughMeasure,
            Self::MeasureRough { .. } => JobKey::RoughFill,
        }
    }

    /// Whether a running job of this kind reports progress while it runs: a plan, a mesh
    /// import, an inclusion's mesh file and the design meshes.
    #[must_use]
    pub const fn streams_progress(&self) -> bool {
        matches!(
            self,
            Self::Plan(_)
                | Self::ImportMesh { .. }
                | Self::EditInclusion { .. }
                | Self::DesignMeshes { .. }
                | Self::Measure { .. }
        )
    }

    /// Whether a running job of this kind can be asked to stop early with a partial answer:
    /// a plan, whose hooks' `should_stop` reads the cancel flag.
    #[must_use]
    pub const fn supports_graceful_cancel(&self) -> bool {
        matches!(self, Self::Plan(_))
    }
}
