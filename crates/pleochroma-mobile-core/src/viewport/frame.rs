//! The viewport's raster work.
//!
//! A [`RasterJob`] describes one picture, a [`RasterWorker`] turns it into a
//! [`RasterFrame`] with the same `pleochroma_solid` pipeline the web app and the desktop run.
//!
//! The worker is stateful, like the desktop's render thread: it keeps the
//! planner/rasterizer pipeline, the mesh cache and the masts of the last committed
//! design, and decides per job whether the picture needs a **replan** (the design, its
//! solve, the selection or the diagram layout changed), a **reproject** (only the camera,
//! size or view mode changed) or an **overlay** pass (only highlights changed). One edit
//! costs one plan and one frame: a replan that overruns the preview budget comes back held
//! over (the previous planes, dimmed, with a status line) and no further pass follows it;
//! the frame stays until the next solvable edit. Every later reproject or overlay frame
//! keeps that status and the held-over flag. A job of a new design epoch (New, Open, Load)
//! first makes the worker forget the previous design's mesh cache, masts and planes.
//!
//! The worker never touches the UI. The app keeps one worker behind a mutex on a
//! dedicated [`BackgroundQueue`](crate::tasks::BackgroundQueue) and hands every job a
//! `Generation` token; a job that a newer one has superseded is skipped before it does
//! any work.

use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};

use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    manipulate::{
        HandleTarget,
        target::{DrawnFrame, handle_map, masts_aligned, target_for},
    },
    solve_policy::{SolveCostEstimate, should_solve_synchronously_for},
};
use pleochroma_solid::{
    diagram2d::DiagramFrame,
    facet_map::FacetMap,
    live_update::{DirtySolver, RealSolver},
    preview::{
        CameraPose, DEFAULT_MESH_BOUNDING_RADIUS, FacetOverlay, FacetTables, FrameGeometry,
        PickBuffer, PreviewPipeline, RenderedFrame, panel_kind_from_index, restyle_for_theme,
        view::{
            RasterLimits, ReplanBasis, ReplanInputs, SOLID_MIN_ASPECT, diagram_raster_size,
            facets_of_tiers, plan_job, plans_without_solver, raster_size_for_view, replan_basis,
            with_min_aspect,
        },
    },
    raster::{FontSource, SolidStyle},
};

use super::ViewMode;

/// The longest raster edge on a phone (a compact window) by default.
pub const DEFAULT_MAX_EDGE: u32 = 1280;
/// The longest raster edge on a medium or expanded window (a tablet).
pub const LARGE_MAX_EDGE: u32 = 1600;
/// The longest raster edge in battery saver mode.
pub const BATTERY_SAVER_MAX_EDGE: u32 = 960;
/// The largest device pixel ratio honored (the raster cost grows with its square). The
/// picture is drawn at the window's scale factor up to this, then shown at logical size.
pub const MAX_DEVICE_PIXEL_RATIO: f32 = 3.0;

/// The longest raster edge for a window class and the battery saver setting.
#[must_use]
pub const fn max_edge_for(compact: bool, battery_saver: bool) -> u32 {
    if battery_saver {
        BATTERY_SAVER_MAX_EDGE
    } else if compact {
        DEFAULT_MAX_EDGE
    } else {
        LARGE_MAX_EDGE
    }
}
/// The smallest raster edge, in pixels.
pub const MIN_EDGE: u32 = 64;
/// The narrowest Diagram raster with all three panels (keeps neighbouring labels apart).
pub const DIAGRAM_MIN_WIDTH: u32 = 1200;
/// The narrowest Diagram raster with one enlarged panel.
pub const DIAGRAM_MIN_WIDTH_ENLARGED: u32 = 720;

/// The raster size for a view of `view` logical px on a display with `scale_factor`.
#[must_use]
pub fn raster_size(
    mode: ViewMode,
    enlarged: bool,
    view: (f32, f32),
    scale_factor: f32,
    max_edge: u32,
) -> (u32, u32) {
    let limits = RasterLimits {
        max_device_pixel_ratio: MAX_DEVICE_PIXEL_RATIO,
        min_edge: MIN_EDGE,
        max_edge: max_edge.max(MIN_EDGE),
    };
    // The viewport only stores finite view sizes (`set_view` refuses the others), so the
    // fallback is the smallest raster and never reached from the app.
    let smallest = (MIN_EDGE, MIN_EDGE);
    match mode {
        ViewMode::Diagram => diagram_raster_size(
            view.0,
            view.1,
            scale_factor,
            limits,
            if enlarged {
                DIAGRAM_MIN_WIDTH_ENLARGED
            } else {
                DIAGRAM_MIN_WIDTH
            },
        )
        .unwrap_or(smallest),
        ViewMode::Solid | ViewMode::Render => {
            raster_size_for_view(view.0, view.1, scale_factor, limits).map_or(smallest, |size| {
                with_min_aspect(size, SOLID_MIN_ASPECT, MIN_EDGE)
            })
        }
    }
}

/// The status of a [`FrameKind::Waiting`] frame.
pub const WAITING_STATUS: &str = "Solve the design to see it in the viewport.";

/// Everything one picture depends on. Built on the UI thread, run on the worker.
#[derive(Debug, Clone)]
pub struct RasterJob {
    /// The queue token: the job runs only while it is still the newest.
    pub token: u64,
    /// The design to draw: the committed design, or the Slice tool's provisional clone.
    pub design: Arc<Design>,
    /// The design generation (a provisional tag, which carries the revision, for a provisional design).
    pub generation: u64,
    /// The masts of a solve that is current for `generation`, if there is one.
    pub solved: Option<Vec<SolvedTier>>,
    /// For a provisional design: the masts to chain from and the tiers to re-solve.
    pub chain: Option<(Vec<SolvedTier>, BTreeSet<usize>)>,
    /// The orbit camera.
    pub camera: CameraPose,
    /// The raster size in pixels.
    pub size: (u32, u32),
    /// Solid or Diagram.
    pub mode: ViewMode,
    /// The selected tier (tinted in the picture and carrying the handles).
    pub selected_tier: Option<usize>,
    /// The multi-selected tiers (outlined).
    pub multi_selected: BTreeSet<usize>,
    /// The facet the last tap or long press landed on (outlined).
    pub selected_facet: Option<u32>,
    /// The provisional tier's facets (outlined green).
    pub provisional_facets: Vec<u32>,
    /// The facets of tiers that follow a handle drag (outlined orange).
    pub moved_facets: Vec<u32>,
    /// The enlarged diagram panel (`-1` for all three).
    pub enlarged_panel: i32,
    /// The facet the handles sit on, when it belongs to the selected tier.
    pub remembered_facet: Option<u32>,
    /// Whether to work out where the handles go.
    pub want_handles: bool,
    /// Whether `design` is the Slice tool's provisional clone.
    pub provisional: bool,
    /// Whether the app's theme is high contrast: the Solid view is then drawn with
    /// `SolidStyle::high_contrast()`. The library thumbnails leave it off, on purpose.
    pub high_contrast: bool,
    /// The display scale factor the picture is shown at (raster pixels per logical pixel):
    /// every text of the picture is sized for it. `1.0` for a picture with no display.
    pub display_scale: f32,
    /// The design epoch (`ViewportState::design_replaced`): a change tells the worker the
    /// design was replaced wholesale, so it drops everything of the previous one.
    pub design_epoch: u64,
}

/// The planner's style for `job`: the high-contrast palette when the job asks for it.
fn style_for_job(style: SolidStyle, job: &RasterJob) -> SolidStyle {
    restyle_for_theme(style, job.high_contrast)
}

/// What a frame carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    /// A finished picture.
    Image,
    /// The design needs a solve that cannot run here; the last picture stays up.
    Waiting,
}

/// One finished picture with the tables picking and the handles need.
#[derive(Debug)]
pub struct RasterFrame {
    /// Whether this is a picture or a request to wait.
    pub kind: FrameKind,
    /// The token of the job it answers.
    pub token: u64,
    /// The design generation it shows.
    pub generation: u64,
    /// The view the picture belongs to (a Diagram job whose diagram could not be built
    /// shows the solid).
    pub shown: ViewMode,
    /// Whether it shows the Slice tool's provisional design.
    pub provisional: bool,
    /// Width and height of the picture in pixels.
    pub size: (u32, u32),
    /// RGBA8 pixels, row-major (emptied by the UI once it has made an image of them).
    pub rgba: Vec<u8>,
    /// The solid's per-pixel facet ids (Solid view).
    pub pick: Option<PickBuffer>,
    /// The diagram's pick, tooth and panel tables, with its `color` emptied (Diagram view).
    pub diagram: Option<DiagramFrame>,
    /// The facet tables of the mesh drawn: facet id to the text a long press shows
    /// (`hover_text`) and to the tier that owns it (`facet_tier`).
    pub tables: Arc<FacetTables>,
    /// The mesh the picture was drawn from, with the pose and size used.
    pub geometry: Option<FrameGeometry>,
    /// Where the handles go for the selected tier (committed designs only).
    pub target: Option<HandleTarget>,
    /// The masts the picture was planned from; aligned with the design's tiers.
    pub masts: Option<Vec<SolvedTier>>,
    /// The generation [`Self::masts`] were solved for. It is older than
    /// [`Self::generation`] when the design at that generation did not solve and the
    /// picture was drawn from earlier masts.
    pub masts_generation: u64,
    /// A one-line reason when the picture is not the design's current state.
    pub status: String,
    /// The stone drawn is not the design's current result (the planner overran its budget
    /// and the planes are the previous solve's, or the planes do not close): the picture
    /// is dimmed.
    pub held_over: bool,
    /// Whether a real solid was drawn.
    pub has_solid: bool,
    /// The shown solid's bounding radius.
    pub bounding_radius: f64,
    /// How long the job took on the worker.
    pub took: Duration,
}

impl RasterFrame {
    /// A frame that only says the design must be solved first.
    fn waiting(job: &RasterJob, status: String) -> Self {
        Self {
            kind: FrameKind::Waiting,
            token: job.token,
            generation: job.generation,
            shown: job.mode,
            provisional: job.provisional,
            size: job.size,
            rgba: Vec::new(),
            pick: None,
            diagram: None,
            tables: Arc::default(),
            geometry: None,
            target: None,
            masts: None,
            masts_generation: 0,
            status,
            held_over: false,
            has_solid: false,
            bounding_radius: DEFAULT_MESH_BOUNDING_RADIUS,
            took: Duration::ZERO,
        }
    }
}

/// The part of a job the worker compares to its last one.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    generation: u64,
    solved: bool,
    selected_tier: Option<usize>,
    enlarged_panel: i32,
    provisional: bool,
    high_contrast: bool,
    mode: ViewMode,
    camera: CameraPose,
    size: (u32, u32),
    multi_selected: BTreeSet<usize>,
    selected_facet: Option<u32>,
    provisional_facets: Vec<u32>,
    moved_facets: Vec<u32>,
}

impl Seen {
    fn of(job: &RasterJob) -> Self {
        Self {
            generation: job.generation,
            solved: job.solved.is_some(),
            selected_tier: job.selected_tier,
            enlarged_panel: job.enlarged_panel,
            provisional: job.provisional,
            high_contrast: job.high_contrast,
            mode: job.mode,
            camera: job.camera,
            size: job.size,
            multi_selected: job.multi_selected.clone(),
            selected_facet: job.selected_facet,
            provisional_facets: job.provisional_facets.clone(),
            moved_facets: job.moved_facets.clone(),
        }
    }

    fn needs_replan(&self, now: &Self) -> bool {
        self.generation != now.generation
            || self.solved != now.solved
            || self.selected_tier != now.selected_tier
            || self.enlarged_panel != now.enlarged_panel
            || self.provisional != now.provisional
            || self.high_contrast != now.high_contrast
    }

    fn needs_reproject(&self, now: &Self) -> bool {
        self.mode != now.mode || self.camera != now.camera || self.size != now.size
    }

    fn needs_overlay(&self, now: &Self) -> bool {
        self.multi_selected != now.multi_selected
            || self.selected_facet != now.selected_facet
            || self.provisional_facets != now.provisional_facets
            || self.moved_facets != now.moved_facets
    }
}

/// Plans and draws jobs; see the module documentation.
pub struct RasterWorker {
    pipeline: PreviewPipeline,
    /// The design the last committed replan came from and its masts.
    cache: Option<(Arc<Design>, Vec<SolvedTier>)>,
    cache_rev: u64,
    cache_generation: u64,
    /// The facet map of `cache`, with the revision it was built for.
    facet_map: Option<(u64, FacetMap)>,
    seen: Option<Seen>,
    /// The design epoch of the last job.
    epoch: u64,
    /// The solver a replan asks for masts: [`RealSolver`] in the app, a counting one in a test
    /// ([`Self::with_solver`]).
    solver: Arc<dyn DirtySolver + Send + Sync>,
    /// Where the fonts of the picture's texts come from, when not the built-in ones
    /// ([`Self::set_font_source`]); kept across a new design.
    font_source: Option<FontSource>,
}

impl Default for RasterWorker {
    fn default() -> Self {
        Self::new()
    }
}

impl RasterWorker {
    /// A worker that has drawn nothing yet.
    #[must_use]
    pub fn new() -> Self {
        Self::with_solver(Arc::new(RealSolver))
    }

    /// A worker that has drawn nothing yet and asks `solver` for the masts of every replan
    /// ([`RealSolver`] for [`Self::new`]): the seam a test counts solves through.
    #[must_use]
    pub fn with_solver(solver: Arc<dyn DirtySolver + Send + Sync>) -> Self {
        Self {
            pipeline: PreviewPipeline::new(),
            cache: None,
            cache_rev: 0,
            cache_generation: 0,
            facet_map: None,
            seen: None,
            epoch: 0,
            solver,
            font_source: None,
        }
    }

    /// Draws the texts of every picture from now on with fonts opened by `source`: a carried
    /// value of the worker, so a font that cannot open can be handed in and its sentence reaches
    /// the status line ([`RasterFrame::status`]).
    pub fn set_font_source(&mut self, source: FontSource) {
        self.font_source = Some(source);
        self.pipeline.set_font_source(source);
    }

    /// Forgets the design drawn until now: the pipeline (mesh cache, last closed stone,
    /// planes), the cached masts, the facet map and what the last job looked like. The
    /// next job plans from scratch. The display scale is the job's and is set again by it.
    fn forget_design(&mut self) {
        self.pipeline = PreviewPipeline::new();
        if let Some(source) = self.font_source {
            self.pipeline.set_font_source(source);
        }
        self.cache = None;
        self.cache_rev += 1;
        self.cache_generation = 0;
        self.facet_map = None;
        self.seen = None;
    }

    /// Hands back a diagram the viewport no longer reads (see
    /// `ViewportState::take_spent_diagram`): the next Diagram draw reuses its buffers.
    pub fn recycle_diagram(&mut self, frame: DiagramFrame) {
        self.pipeline.recycle_diagram(frame);
    }

    /// Hands back a Solid pick buffer the viewport no longer reads (see
    /// `ViewportState::take_spent_pick`): the next Solid draw clears and fills its allocation.
    pub fn recycle_pick(&mut self, pick: PickBuffer) {
        self.pipeline.recycle_pick(pick);
    }

    /// Runs `job`.
    ///
    /// `is_current` says whether a newer job has superseded it (checked before any work);
    /// `emit` receives the finished frame. Emits nothing for a superseded job or when nothing
    /// the picture depends on changed. One job costs one plan: a frame that is held over
    /// stays until the next solvable edit.
    pub fn run(
        &mut self,
        job: &RasterJob,
        is_current: &dyn Fn() -> bool,
        emit: &mut dyn FnMut(RasterFrame),
    ) {
        if !is_current() {
            return;
        }
        if job.design_epoch != self.epoch {
            self.epoch = job.design_epoch;
            self.forget_design();
        }
        let started = Instant::now();
        let now = Seen::of(job);
        let planned_before = self.pipeline.memory().geometry().is_some();
        let (replan, reproject, overlay) = match &self.seen {
            Some(previous) if planned_before => (
                previous.needs_replan(&now),
                previous.needs_reproject(&now),
                previous.needs_overlay(&now),
            ),
            _ => (true, false, false),
        };
        if replan {
            self.replan(job, emit, started);
        } else if reproject || overlay {
            if let Some(frame) = self.redraw(job, reproject, overlay, started) {
                emit(frame);
            }
            self.seen = Some(now);
        }
    }

    /// The replan path: plan and draw once.
    fn replan(&mut self, job: &RasterJob, emit: &mut dyn FnMut(RasterFrame), started: Instant) {
        let Some(frame) = self.plan_and_draw(job, started) else {
            return;
        };
        let waiting = frame.kind == FrameKind::Waiting;
        emit(frame);
        if !waiting {
            // A waiting frame leaves `seen` alone: the next job must try again.
            self.seen = Some(Seen::of(job));
        }
    }

    /// Whether a full solve of `design` may run on the worker: the editor's rule for an
    /// inline solve (few planes, no tier targets), or a design that plans without a solver
    /// (every tier pinned and no tier target).
    fn full_solve_allowed(design: &Design) -> bool {
        plans_without_solver(design)
            || should_solve_synchronously_for(SolveCostEstimate::of(design), None)
    }

    /// Plans `job` and draws it. `None` when the pipeline produced no frame.
    fn plan_and_draw(&mut self, job: &RasterJob, started: Instant) -> Option<RasterFrame> {
        let basis = if job.provisional {
            job.chain
                .clone()
                .map_or(ReplanBasis::FullSolve, |(last_solved, dirty)| {
                    ReplanBasis::Chain { last_solved, dirty }
                })
        } else {
            replan_basis(
                &job.design,
                job.solved.as_deref(),
                self.cache
                    .as_ref()
                    .map(|(design, masts)| (design.as_ref(), masts.as_slice())),
            )
        };
        if matches!(basis, ReplanBasis::FullSolve) && !Self::full_solve_allowed(&job.design) {
            return Some(RasterFrame::waiting(job, WAITING_STATUS.to_owned()));
        }
        let mut planned = PreviewPipeline::plan_with(
            plan_job(ReplanInputs {
                design: Arc::clone(&job.design),
                generation: job.generation,
                basis,
                camera: job.camera,
                size: job.size,
                selected_tier: job.selected_tier,
                custom_materials: &[],
                view_mode: job.mode.pipeline_mode(),
                tint_preform: true,
                enlarged_panel: panel_kind_from_index(job.enlarged_panel),
                cut_steps: None,
            }),
            &*self.solver,
        );
        planned.style = style_for_job(std::mem::take(&mut planned.style), job);
        let solved = planned
            .unsolvable_status
            .is_none()
            .then(|| planned.solved.clone())
            .flatten();
        if !job.provisional
            && let Some(masts) = &solved
        {
            self.cache = Some((Arc::clone(&job.design), masts.clone()));
            self.cache_rev += 1;
            self.cache_generation = job.generation;
        }
        self.pipeline.set_display_scale(job.display_scale);
        let rendered = self.pipeline.render_planned(planned)?;
        let rendered = self.with_overlay(job, rendered);
        let masts = if job.provisional {
            solved
        } else {
            self.aligned_cache_masts(&job.design)
        };
        Some(self.package(job, rendered, masts, started))
    }

    /// The overlay a job asks for, with the multi-selection resolved to facet ids.
    fn overlay_of(job: &RasterJob, tables: &FacetTables) -> FacetOverlay {
        FacetOverlay {
            hovered: None,
            selected_facet: job.selected_facet,
            multi_selected: facets_of_tiers(tables, job.design.tiers.len(), &job.multi_selected),
            provisional: job.provisional_facets.clone(),
            moved: job.moved_facets.clone(),
            numbering: Some(tables.numbering()),
        }
    }

    /// A planned frame starts without highlights; put the job's back.
    fn with_overlay(&mut self, job: &RasterJob, frame: RenderedFrame) -> RenderedFrame {
        let overlay = Self::overlay_of(job, &frame.tables);
        if overlay.is_clear() {
            return frame;
        }
        // The overlay frame keeps the planned frame's status and dimming.
        self.pipeline.update_overlay(overlay).unwrap_or(frame)
    }

    /// The reproject / overlay path: no planning.
    fn redraw(
        &mut self,
        job: &RasterJob,
        reproject: bool,
        overlay: bool,
        started: Instant,
    ) -> Option<RasterFrame> {
        self.pipeline.set_display_scale(job.display_scale);
        let mut frame = if reproject {
            let meta = &job.design.meta;
            let gear = (meta.gear_teeth_abs(), meta.gear_index_offset);
            self.pipeline
                .reproject(job.camera, job.size, job.mode.pipeline_mode(), Some(gear))
        } else {
            None
        };
        if overlay {
            let overlay = Self::overlay_of(job, self.pipeline.memory().tables());
            frame = self.pipeline.update_overlay(overlay).or(frame);
        }
        let rendered = frame?;
        let masts = if job.provisional {
            None
        } else {
            self.aligned_cache_masts(&job.design)
        };
        Some(self.package(job, rendered, masts, started))
    }

    /// The cached masts when they describe `design`'s tiers one to one.
    fn aligned_cache_masts(&self, design: &Design) -> Option<Vec<SolvedTier>> {
        self.cache
            .as_ref()
            .filter(|(_, masts)| masts_aligned(design.tiers.len(), masts.len()))
            .map(|(_, masts)| masts.clone())
    }

    /// Turns a rendered frame into the UI's [`RasterFrame`].
    fn package(
        &mut self,
        job: &RasterJob,
        mut rendered: RenderedFrame,
        masts: Option<Vec<SolvedTier>>,
        started: Instant,
    ) -> RasterFrame {
        let diagram = if job.mode == ViewMode::Diagram {
            rendered.diagram.take()
        } else {
            None
        };
        let (shown, size, rgba, pick, diagram) = match diagram {
            Some(diagram) => {
                let size = (diagram.width(), diagram.height());
                // A copy: the frame keeps its own color buffer, so that it is handed back
                // whole and the next diagram draws into it without allocating one.
                let rgba = diagram.color().to_vec();
                (ViewMode::Diagram, size, rgba, None, Some(diagram))
            }
            None => (
                ViewMode::Solid,
                self.pipeline.size(),
                self.pipeline.solid_rgba().to_vec(),
                Some(rendered.pick),
                None,
            ),
        };
        let drawn = DrawnFrame::of(&rendered.tables, rendered.held_over);
        let target = if shown == ViewMode::Solid
            && job.want_handles
            && !job.provisional
            && rendered.generation == job.generation
        {
            rendered
                .geometry
                .as_ref()
                .and_then(|geometry| self.place_target(job, geometry, drawn))
        } else {
            None
        };
        let masts_generation = if job.provisional {
            job.generation
        } else {
            self.cache_generation
        };
        RasterFrame {
            kind: FrameKind::Image,
            token: job.token,
            generation: rendered.generation,
            shown,
            provisional: job.provisional,
            size,
            rgba,
            pick,
            diagram,
            tables: rendered.tables,
            geometry: rendered.geometry,
            target,
            masts,
            masts_generation,
            status: rendered.status,
            held_over: rendered.held_over,
            has_solid: rendered.has_solid,
            bounding_radius: rendered.mesh_bounding_radius,
            took: started.elapsed(),
        }
    }

    /// Where the handles go on the selected tier of the committed design, when the
    /// facet map of the cached masts describes the frame on screen.
    fn place_target(
        &mut self,
        job: &RasterJob,
        geometry: &FrameGeometry,
        drawn: DrawnFrame,
    ) -> Option<HandleTarget> {
        if self.cache_generation != job.generation {
            return None;
        }
        let tier = job.selected_tier?;
        let (design, masts) = self.cache.as_ref()?;
        let design = Arc::clone(design);
        if self.facet_map.as_ref().map(|(rev, _)| *rev) != Some(self.cache_rev) {
            // The planner's own provenance, concave tool facets included, so the ids are the
            // frame's; the frame's numbering stamp decides whether they still line up.
            let map = handle_map(&design, masts)?;
            self.facet_map = Some((self.cache_rev, map));
        }
        let (_, map) = self.facet_map.as_ref()?;
        target_for(
            geometry,
            drawn,
            map,
            &design,
            tier,
            job.remembered_facet,
            false,
        )
    }
}

/// Runs one job on a fresh worker and returns its (first) frame: the one-shot form of
/// [`RasterWorker::run`], for tests and tools.
#[must_use]
pub fn render(job: &RasterJob) -> Option<RasterFrame> {
    let mut worker = RasterWorker::new();
    let mut first = None;
    worker.run(job, &|| true, &mut |frame| {
        if first.is_none() {
            first = Some(frame);
        }
    });
    first
}
