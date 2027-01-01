//! [`PreviewPipeline`]: the frame pipeline run synchronously on one thread, for the web
//! app's main thread.
//!
//! It owns a [`MeshCache`], the solid and edges [`SolidRasterizer`]s and the
//! [`WorkerMemory`], and calls the same [`super::build_planned_frame`] and [`render_request`]
//! functions as the desktop's workers, so both apps produce the same bytes (see the
//! identity test in `tests.rs`).

use super::{
    codes::{ViewMode, ViewSerial},
    plan::build_planned_frame_with,
    render::{RenderedFrame, forget_document, render_request},
    request::{PlanJob, PlannedFrame, RedrawRequest},
    state::WorkerMemory,
    types::{CameraPose, FacetOverlay, GearWheel, PickBuffer},
};
use crate::{
    diagram2d::DiagramFrame,
    live_update::{DirtySolver, RealSolver},
    mesh_cache::MeshCache,
    raster::{FontSource, SolidRasterizer},
};
use std::sync::Arc;

/// The single-threaded frame pipeline -- see the module doc comment.
pub struct PreviewPipeline {
    mesh_cache: MeshCache,
    rasterizer: SolidRasterizer,
    edges_rasterizer: SolidRasterizer,
    memory: WorkerMemory,
}

impl Default for PreviewPipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl PreviewPipeline {
    /// An empty pipeline: nothing planned, 1 x 1 rasterizers.
    #[must_use]
    pub fn new() -> Self {
        Self {
            mesh_cache: MeshCache::default(),
            rasterizer: SolidRasterizer::one_pixel(),
            edges_rasterizer: SolidRasterizer::one_pixel(),
            memory: WorkerMemory::default(),
        }
    }

    /// Sets the display scale factor the frames drawn from now on size their text for: the
    /// raster pixels per logical pixel the picture is shown at. A value that is not a positive
    /// number is ignored; the default is `1`.
    pub fn set_display_scale(&mut self, scale: f32) {
        self.memory.set_display_scale(scale);
    }

    /// Sets where the fonts of the texts of the frames drawn from now on come from (see
    /// [`WorkerMemory::with_font_source`]); a carried value of this pipeline, not a global.
    pub fn set_font_source(&mut self, source: FontSource) {
        self.memory.font_source = Some(source);
    }

    /// Plans `job` ([`super::build_planned_frame`]) without drawing it, so a caller can inspect
    /// [`PlannedFrame::unsolvable_status`]/[`PlannedFrame::solved`] before handing it to
    /// [`Self::render_planned`].
    #[must_use]
    pub fn plan(job: PlanJob) -> PlannedFrame {
        Self::plan_with(job, &RealSolver)
    }

    /// [`Self::plan`] with the solver given (the seam a test counts solves through; the
    /// production solver is [`RealSolver`]). The frame is not themed.
    #[must_use]
    pub fn plan_with(job: PlanJob, solver: &dyn DirtySolver) -> PlannedFrame {
        build_planned_frame_with(job, false, solver)
    }

    /// Draws a planned frame (the desktop's `RedrawRequest::Planned`).
    pub fn render_planned(&mut self, planned: PlannedFrame) -> Option<RenderedFrame> {
        self.render(RedrawRequest::Planned(Box::new(planned)))
    }

    /// [`Self::plan`] then [`Self::render_planned`].
    pub fn replan(&mut self, job: PlanJob) -> Option<RenderedFrame> {
        let planned = Self::plan(job);
        self.render_planned(planned)
    }

    /// Re-renders the last planned (or reprojected) planes at a new camera pose,
    /// size or view mode (the desktop's `RedrawRequest::Reproject`). `None` before
    /// anything was planned.
    pub fn reproject(
        &mut self,
        camera: CameraPose,
        size: (u32, u32),
        view_mode: ViewMode,
        gear: Option<(u32, f64)>,
    ) -> Option<RenderedFrame> {
        let geometry = Arc::clone(self.memory.geometry()?);
        let stone_generation = self.memory.generation();
        self.render(RedrawRequest::Reproject {
            geometry,
            stone_generation,
            camera,
            size,
            view_mode,
            gear: gear.map(|(teeth, index_offset)| GearWheel::teeth_only(teeth, index_offset)),
            view_serial: ViewSerial::next(),
            overlay: None,
            echo: false,
        })
    }

    /// Forgets the replaced document's current and last closed stone, tables and generation
    /// together with the mesh cache. The view and its setup are preserved.
    pub fn forget_document(&mut self) {
        forget_document(&mut self.mesh_cache, &mut self.memory);
    }

    /// Re-renders with a new hover/click/multi-select highlight (the desktop's
    /// `RedrawRequest::UpdateFacetOverlay`). `None` before the first frame.
    pub fn update_overlay(&mut self, overlay: FacetOverlay) -> Option<RenderedFrame> {
        self.render(RedrawRequest::UpdateFacetOverlay(overlay))
    }

    /// Runs any request through [`render_request`].
    pub fn render(&mut self, request: RedrawRequest) -> Option<RenderedFrame> {
        render_request(
            &mut self.mesh_cache,
            &mut self.rasterizer,
            &mut self.edges_rasterizer,
            &mut self.memory,
            request,
        )
    }

    /// Hands back a whole diagram frame the caller no longer reads; the next Diagram frame is
    /// drawn into its buffers (pixels, facet and tooth picks, depth). See
    /// [`WorkerMemory::recycle_diagram`].
    pub fn recycle_diagram(&mut self, frame: DiagramFrame) {
        self.memory.recycle_diagram(frame);
    }

    /// Hands back the pick buffer of a frame the caller no longer reads; the next Solid frame
    /// fills its allocation. See [`WorkerMemory::recycle_pick`].
    pub fn recycle_pick(&mut self, pick: PickBuffer) {
        self.memory.recycle_pick(pick);
    }

    /// The last frame's solid image: RGBA8, row-major, `size()` pixels.
    #[must_use]
    pub fn solid_rgba(&self) -> &[u8] {
        self.rasterizer.color()
    }

    /// The last frame's solid image size in pixels.
    #[must_use]
    pub const fn size(&self) -> (u32, u32) {
        (self.rasterizer.width(), self.rasterizer.height())
    }

    /// The last "Both" edges layer: RGBA8, only meaningful after a frame with
    /// [`RenderedFrame::has_edges`].
    #[must_use]
    pub fn edges_rgba(&self) -> &[u8] {
        self.edges_rasterizer.color()
    }

    /// What the pipeline remembers between requests (the last planes, pose,
    /// size, generation and styles).
    #[must_use]
    pub const fn memory(&self) -> &WorkerMemory {
        &self.memory
    }
}
