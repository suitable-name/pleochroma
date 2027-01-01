//! Fixtures the preview tests share: the pin design, the jobs, requests and the worker built
//! from it.
//!
//! The pin design, its camera, overlay and the frame pins live in
//! [`crate::preview::test_pins`] (the desktop's tests read the same ones) and are re-exported
//! here. One helper builds each thing every test needs (a planned pipeline, a replan, a
//! reproject request, a worker), so a test states what it checks and not how a frame is made.

use crate::{
    mesh_cache::MeshCache,
    preview::{
        CameraPose, PlanJob, PlannedFrame, PreviewPipeline, RedrawRequest, RenderedFrame,
        StoneGeometryBuf, ViewMode, ViewSerial, WorkerMemory, build_planned_frame,
        panel_kind_from_index, render_request,
        test_pins::pin_plan_job,
        view::{self, ReplanBasis, ReplanInputs},
    },
    raster::SolidRasterizer,
};
use glam::Vec3;
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
use std::{collections::BTreeSet, sync::Arc};

pub(super) use crate::preview::test_pins::{PIN_CAMERA, pin_design, pin_overlay, rbc_tier};

/// The raster size of the state tests: small, so a frame is cheap.
pub(super) const SMALL: (u32, u32) = (64, 48);

/// The hash of `bytes` the pins are recorded with.
pub(super) fn fnv(bytes: &[u8]) -> u64 {
    crate::mesh_cache::fnv1a_64(bytes.iter().copied())
}

/// The hash of `values` as little-endian bytes.
pub(super) fn fnv_u32(values: &[u32]) -> u64 {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    fnv(&bytes)
}

/// The job the desktop's `submit_preview_replan_for` builds for the pins: a full
/// solve, tier 2 selected, generation 3.
pub(super) fn desktop_job(view_mode: u8, size: (u32, u32), enlarged_panel: i32) -> PlanJob {
    pin_plan_job(mode(view_mode), size, panel_kind_from_index(enlarged_panel))
}

/// The view mode a test names by its UI code.
pub(super) fn mode(code: u8) -> ViewMode {
    ViewMode::from_index(code).expect("a test names a known view mode")
}

/// The planes the pipeline remembers, as `(normal, offset)` half-spaces.
pub(super) fn remembered_planes(pipeline: &PreviewPipeline) -> Vec<(glam::Vec3, f32)> {
    pipeline
        .memory()
        .geometry()
        .expect("planes remembered")
        .halfspaces()
}

/// The whole stone the pipeline remembers: planes, tools, placements and the preform count,
/// which is part of the stone's identity.
pub(super) fn remembered_stone(pipeline: &PreviewPipeline) -> Arc<StoneGeometryBuf> {
    Arc::clone(pipeline.memory().geometry().expect("a stone remembered"))
}

/// The whole stone a planned frame draws, as the render side remembers it after the frame.
pub(super) fn planned_stone(frame: &PlannedFrame) -> StoneGeometryBuf {
    StoneGeometryBuf {
        tools: frame.tools.clone(),
        placements: frame.placements.clone(),
        ..StoneGeometryBuf::from_halfspaces(&frame.planes)
            .with_preform_planes(frame.preform_plane_count)
    }
}

/// `stone` with its planes replaced by `planes`: the tools and the preform count stay, so
/// only the planes differ (an ULP of noise, or one moved plane).
pub(super) fn with_halfspaces(
    stone: &StoneGeometryBuf,
    planes: &[(glam::Vec3, f32)],
) -> StoneGeometryBuf {
    StoneGeometryBuf {
        planes: StoneGeometryBuf::from_halfspaces(planes).planes,
        ..stone.clone()
    }
}

/// A `Reproject` of the stone made of the bare `planes` (no tools, no preform), stamped as a
/// view asked for now. A reproject of a stone a design planned goes through
/// [`reproject_stone`] with that stone's whole geometry instead.
pub(super) fn reproject_request(
    planes: &[(glam::Vec3, f32)],
    camera: CameraPose,
    size: (u32, u32),
    view_mode: ViewMode,
) -> RedrawRequest {
    reproject_stone(
        &StoneGeometryBuf::from_halfspaces(planes),
        camera,
        size,
        view_mode,
    )
}

/// A `Reproject` of `stone`, stamped as a view asked for now: the request the apps send, with
/// the geometry they hold.
pub(super) fn reproject_stone(
    stone: &StoneGeometryBuf,
    camera: CameraPose,
    size: (u32, u32),
    view_mode: ViewMode,
) -> RedrawRequest {
    reproject_stamped(stone, 0, camera, size, view_mode)
}

/// [`reproject_stone`] of a stone with the order `stone_generation`.
pub(super) fn reproject_stamped(
    stone: &StoneGeometryBuf,
    stone_generation: u64,
    camera: CameraPose,
    size: (u32, u32),
    view_mode: ViewMode,
) -> RedrawRequest {
    RedrawRequest::Reproject {
        geometry: Arc::new(stone.clone()),
        stone_generation,
        camera,
        size,
        view_mode,
        gear: None,
        view_serial: ViewSerial::next(),
        overlay: None,
        echo: false,
    }
}

/// A job of the pin camera for `design` with the given masts, for the tests of other
/// modules that only need some plannable job.
pub(in crate::preview) fn plan_job_for(
    design: Arc<Design>,
    dirty: BTreeSet<usize>,
    last_solved: Option<Vec<SolvedTier>>,
    n_d: f64,
) -> PlanJob {
    PlanJob {
        design,
        basis: last_solved.map_or(ReplanBasis::FullSolve, |last_solved| ReplanBasis::Chain {
            last_solved,
            dirty,
        }),
        camera: PIN_CAMERA,
        size: (16, 16),
        selected_tier: None,
        n_d,
        view_mode: ViewMode::Solid,
        view_serial: ViewSerial::next(),
        generation: 9,
        tint_preform: true,
        enlarged_panel: None,
        cut_steps: None,
    }
}

/// The same replan as the web app's `src/views` builds it: [`view::plan_job`]
/// from [`ReplanInputs`].
pub(super) fn web_job(view_mode: u8, size: (u32, u32), enlarged_panel: i32) -> PlanJob {
    web_job_for(mode(view_mode), size, panel_kind_from_index(enlarged_panel))
}

/// [`web_job`] with the view mode and the panel already typed.
pub(super) fn web_job_for(
    view_mode: ViewMode,
    size: (u32, u32),
    enlarged_panel: Option<crate::diagram2d::PanelKind>,
) -> PlanJob {
    view::plan_job(ReplanInputs {
        design: Arc::new(pin_design()),
        generation: 3,
        basis: ReplanBasis::FullSolve,
        camera: PIN_CAMERA,
        size,
        selected_tier: Some(2),
        custom_materials: &[],
        view_mode,
        tint_preform: true,
        enlarged_panel,
        cut_steps: None,
    })
}

/// Replans `pipeline` with `job`: the one replan every test goes through.
pub(super) fn replan(pipeline: &mut PreviewPipeline, job: PlanJob) -> RenderedFrame {
    pipeline
        .replan(job)
        .expect("a test job is never superseded")
}

/// A new pipeline that planned the small Solid view of the pin design, and the frame.
pub(super) fn small_planned_pipeline() -> (PreviewPipeline, RenderedFrame) {
    let mut pipeline = PreviewPipeline::new();
    let frame = replan(&mut pipeline, web_job(0, SMALL, -1));
    (pipeline, frame)
}

// ---- The worker-state tests: designs, jobs and a render worker ----------------------------

/// A tier with one index and the given constraint.
pub(super) fn tier(name: &str, angle_deg: f64, constraint: MeetConstraint) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0],
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// Every tier `ScaleReference`: the planner resolves it with no solver call. No real closure
/// guarantee, so it is for tests that never reach the mesh; [`pin_design`] is the
/// render-path fixture (a real closed solid).
pub(super) fn pinned_design() -> Design {
    Design::new(
        PreformSpec::block(1.0, 1.0, 1.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![
            tier("Table", 0.0, MeetConstraint::ScaleReference(0.5)),
            tier("Pavilion", -40.0, MeetConstraint::ScaleReference(0.6)),
        ],
    )
}

/// One anchored tier plus one free (`MeetExisting`) tier: a real solve is needed.
pub(super) fn free_design() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![
            tier("C1", 30.0, MeetConstraint::ScaleReference(0.6)),
            tier("C2", 40.0, MeetConstraint::MeetExisting),
        ],
    )
}

/// Two tiers that meet nothing: the design does not solve.
pub(super) fn unsolvable_design() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![
            tier("C1", 30.0, MeetConstraint::MeetExisting),
            tier("C2", 40.0, MeetConstraint::MeetExisting),
        ],
    )
}

/// The camera of the worker-state tests: straight on, at distance 5.
pub(super) const FLAT_CAMERA: CameraPose = CameraPose {
    roll: 0.0,
    yaw: 0.0,
    pitch: 0.0,
    distance: 5.0,
    pan: [0.0, 0.0],
};

/// The planes of a box 2 wide and deep and `2 * y_half` high: a closed stone.
pub(super) fn box_planes(y_half: f32) -> Vec<(Vec3, f32)> {
    vec![
        (Vec3::X, 1.0),
        (Vec3::NEG_X, 1.0),
        (Vec3::Y, y_half),
        (Vec3::NEG_Y, y_half),
        (Vec3::Z, 1.0),
        (Vec3::NEG_Z, 1.0),
    ]
}

/// Two planes that never close a stone.
pub(super) fn unbounded_planes() -> Vec<(Vec3, f32)> {
    vec![(Vec3::X, 1.0), (Vec3::NEG_X, 1.0)]
}

/// A minimal [`PlanJob`] for a test that only cares about a couple of fields: a full solve
/// at [`FLAT_CAMERA`], 16 x 16, generation 0. Built with `..` from this, so a new `PlanJob`
/// field never forces every test to list it.
pub(super) fn quick_job(design: Design) -> PlanJob {
    let n_d = design.effective_refractive_index();
    PlanJob {
        design: Arc::new(design),
        basis: ReplanBasis::FullSolve,
        camera: FLAT_CAMERA,
        size: (16, 16),
        selected_tier: None,
        n_d,
        view_mode: ViewMode::Solid,
        view_serial: ViewSerial::next(),
        generation: 0,
        tint_preform: true,
        enlarged_panel: None,
        cut_steps: None,
    }
}

/// A `Planned` request: [`build_planned_frame`] of `design` at `view_mode` (a UI code),
/// `size` and `generation`, boxed. Synchronous.
pub(super) fn planned_request(
    design: Design,
    view_mode: u8,
    size: (u32, u32),
    generation: u64,
) -> RedrawRequest {
    let frame = build_planned_frame(PlanJob {
        size,
        view_mode: mode(view_mode),
        generation,
        ..quick_job(design)
    });
    RedrawRequest::Planned(Box::new(frame))
}

/// A Diagram-view `Reproject` of the 0.6 box.
pub(super) fn diagram_request() -> RedrawRequest {
    reproject_request(&box_planes(0.6), FLAT_CAMERA, (240, 120), ViewMode::Diagram)
}

/// The render side of a worker: the caches and the memory `render_request` threads through.
pub(super) struct Worker {
    /// The mesh cache of the worker.
    pub(super) mesh_cache: MeshCache,
    /// The Solid raster.
    pub(super) rasterizer: SolidRasterizer,
    edges_rasterizer: SolidRasterizer,
    /// What the worker remembers between requests.
    pub(super) memory: WorkerMemory,
}

impl Worker {
    /// A worker with empty memory and 16 x 16 rasters.
    pub(super) fn new() -> Self {
        Self::with_memory(WorkerMemory::default())
    }

    /// A worker that draws the app-owned `outlines` over every frame.
    pub(super) fn with_outlines(outlines: crate::preview::SharedOutlines) -> Self {
        Self::with_memory(WorkerMemory::with_shared(Some(outlines), None))
    }

    /// A worker that starts with `memory`.
    pub(super) fn with_memory(memory: WorkerMemory) -> Self {
        Self {
            mesh_cache: MeshCache::default(),
            rasterizer: SolidRasterizer::new(16, 16),
            edges_rasterizer: SolidRasterizer::new(16, 16),
            memory,
        }
    }

    /// Resolves `request` like the render worker of an app does.
    pub(super) fn render(&mut self, request: RedrawRequest) -> Option<RenderedFrame> {
        render_request(
            &mut self.mesh_cache,
            &mut self.rasterizer,
            &mut self.edges_rasterizer,
            &mut self.memory,
            request,
        )
    }
}
