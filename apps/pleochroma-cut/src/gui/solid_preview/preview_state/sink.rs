//! Where a finished (or status-only) solid-preview frame goes once the worker
//! thread has it -- the [`PreviewSink`] trait and its [`PreviewFrame`] payload.

use super::{
    health::PictureFailure,
    picture::PictureToken,
    request::{PlannedFrame, RedrawRequest},
    types::{FacetOwners, FrameGeometry, PickBuffer},
};
use crate::gui::editor::SolvedPanel;
use pleochroma_solid::preview::StoneGeometryBuf;
use glam::Vec3;
use pleochroma::geometry::{ToolPrimitive, meet_solver::SolvedTier, plane::GpuFacetPlane};
use pleochroma_cut_core::{Design, ManufacturabilityWarning};
use pleochroma_solid::diagram2d::DiagramFrame;
use std::sync::{Arc, Mutex, PoisonError};

/// Where a finished (or status-only) solid-preview frame goes once the worker
/// thread has it.
///
/// Called from the WORKER thread, never the UI thread -- an
/// implementation that needs to touch a Slint window must hop over via
/// `slint::Weak::upgrade_in_event_loop` itself.
///
/// `image` is the Solid raster at the size of the request, background-colored when `has_solid`
/// is `false`. It is `None` for a frame of the Diagram view, which shows no Solid raster.
/// `status` is a short reason when `!has_solid`, and is always set for an `Unsolvable`
/// `Planned` frame, whose drawn solid is the held-over previous one. Only a planned frame
/// carries masts: `solved` is `None` for a camera or highlight frame, and for a plan that did
/// not solve. `freshness.held_over` says the stone drawn is not the design's current result (held
/// over from an earlier solve, or the planes do not close): the picture is dimmed. `edges_image`
/// is `Some` only for a view mode that draws the edges, with a closed arrangement.
///
/// The image is a `SharedPixelBuffer`, not a `slint::Image`, which is not `Send`. The UI
/// thread converts it with `slint::Image::from_rgba8`.
pub trait PreviewSink: Send + Sync + 'static {
    fn apply(&self, frame: PreviewFrame);

    /// Whether this sink reports acceptance or rejection of a delivered viewport frame.
    fn confirms_presentation(&self) -> bool {
        false
    }

    /// Files a completed design plan whose picture is no longer current.
    fn file_plan(&self, _plan: FiledPlan) {}

    /// Called from the PLAN worker once a plan's manufacturability findings are ready, after
    /// its frame went out (see [`LateFindings`]). The default does nothing.
    fn apply_findings(&self, _findings: LateFindings) {}

    /// A worker of the preview could not be started; `sentence` says which and why. The next
    /// request tries again. The default does nothing.
    fn refused(&self, _sentence: String) {}

    /// Called from a worker thread when the planner or the drawing panicked: the picture on
    /// screen is not the one asked for. The default does nothing.
    fn failed(&self, _failure: PictureFailure) {}
}

/// A sink that takes frames and does nothing.
#[cfg(test)]
pub(in crate::gui) struct NullSink;

#[cfg(test)]
impl PreviewSink for NullSink {
    fn apply(&self, _frame: PreviewFrame) {}
}

/// A design plan delivered without drawing the solid picture.
pub struct FiledPlan {
    pub generation: u64,
    pub token: PictureToken,
    pub stone: StoneGeometryBuf,
    pub solved: Option<Vec<SolvedTier>>,
    /// The panel the plan worker built for this plan, when it built one.
    pub panel: Option<Box<SolvedPanel>>,
    /// Tracer-ready planes made on the worker. A refused plane gives `None` and an empty
    /// arrangement gives an empty list.
    pub tracer_planes: Option<Arc<Vec<GpuFacetPlane>>>,
}

impl FiledPlan {
    pub(super) fn from_planned(frame: PlannedFrame, token: PictureToken) -> Self {
        let tracer_planes = super::render::tracer_planes(&frame.planes).map(Arc::new);
        let mut stone = StoneGeometryBuf::from_halfspaces(&frame.planes);
        stone.tools = frame.tools;
        stone.placements = frame.placements;
        stone.preform_plane_count = frame.preform_plane_count;
        Self {
            generation: frame.generation,
            token,
            stone,
            solved: frame.solved,
            panel: None,
            tracer_planes,
        }
    }
}

/// The manufacturability findings of one plan, delivered after its frame. The frame goes
/// first so the picture never waits for the costly concave-tool check.
pub struct LateFindings {
    /// The generation of the plan the findings were computed for.
    pub generation: u64,
    /// The planned design (the allocation the plan job carried).
    pub design: Arc<Design>,
    /// The plan's own solved masts.
    pub masts: Vec<SolvedTier>,
    /// The full pass for `design` and `masts`.
    pub warnings: Arc<Vec<ManufacturabilityWarning>>,
}

/// Whether the stone of a frame is the design's current one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Freshness {
    /// The stone drawn is an older one: the picture of the design as it is now could not be
    /// made.
    pub outdated: bool,
    /// The stone drawn is not the design's current result, so the picture is dimmed.
    pub held_over: bool,
}

type RejectedResize = Box<dyn FnOnce() + Send>;

enum Presentation {
    Pending(Option<RejectedResize>),
    Shown,
    Rejected,
}

/// Decides a matching resize when the window accepts or rejects the previous frame.
pub(in crate::gui) struct PresentationReceipt(Mutex<Presentation>);

impl PresentationReceipt {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(Presentation::Pending(None)))
    }

    /// Returns the request to draw immediately if its predecessor was already rejected.
    /// Pending predecessors take the latest matching resize, for use only if they are rejected.
    pub(super) fn reuse_or_retry(
        &self,
        request: RedrawRequest,
        retry: impl FnOnce(RedrawRequest) + Send + 'static,
    ) -> Option<RedrawRequest> {
        match &mut *self.0.lock().unwrap_or_else(PoisonError::into_inner) {
            Presentation::Rejected => Some(request),
            Presentation::Shown => None,
            Presentation::Pending(on_rejection) => {
                *on_rejection = Some(Box::new(move || retry(request)));
                None
            }
        }
    }

    pub(in crate::gui) fn finish(&self, shown: bool) {
        let next = if shown { Presentation::Shown } else { Presentation::Rejected };
        let previous = std::mem::replace(
            &mut *self.0.lock().unwrap_or_else(PoisonError::into_inner),
            next,
        );
        if let (false, Presentation::Pending(Some(retry))) = (shown, previous) {
            retry();
        }
    }
}

/// One finished worker-thread render -- everything `super::render::render_request`
/// produces. See [`PreviewSink`]'s doc comment for what each field means.
pub struct PreviewFrame {
    /// The Solid raster at the size of the request, background-colored when `has_solid` is
    /// `false`. `None` for a frame of the Diagram view, which shows no Solid raster.
    pub image: Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>,
    pub has_solid: bool,
    /// Whether the stone drawn is older than the design, or held over from an earlier solve.
    pub freshness: Freshness,
    pub status: String,
    pub solved: Option<Vec<SolvedTier>>,
    pub pick: PickBuffer,
    pub edges_image: Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>,
    /// View mode 3's three-panel 2D faceting diagram (`diagram2d::render_diagram`),
    /// built only when the request's `view_mode` was `3` and the arrangement
    /// closed -- `None` otherwise (never built for view modes 0/1/2, matching
    /// `edges_image`'s own "only when asked for" contract).
    pub diagram_image: Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>,
    /// The whole diagram frame drawn, kept as it is: its facet pick (the SAME facet ids as
    /// `pick`, in the diagram's own pixel layout), the index wheel's tooth pick and the panel
    /// layout answer the hover, click and double-click (`DiagramFrame::pick_at`, `tooth_at`,
    /// `panel_at`). Only its colors are copied, into `diagram_image`. The sink keeps it while
    /// it is on screen and hands the one it replaces back to the RENDER worker
    /// (`SolidPreviewState::hand_back_diagram`), whose next diagram is drawn into its buffers.
    /// `None` when no diagram was drawn.
    pub diagram: Option<DiagramFrame>,
    /// The plane arrangement this frame was rendered from, in `(normal, offset)` form. Always
    /// present. The sink copies it into `RenderContext::active_planes` when it differs, so a
    /// later camera orbit does not restore the pre-edit planes.
    pub planes: Vec<(Vec3, f32)>,
    /// [`Self::planes`] as the tracer takes them, made on the worker; `None` when the tracer
    /// refuses one of them (then it gets none).
    pub tracer_planes: Option<Arc<Vec<GpuFacetPlane>>>,
    /// The concave tools subtracted from [`Self::planes`] (empty for a planar design). The sink
    /// copies them into `RenderContext::active_tools` for the same reason.
    pub tools: Vec<ToolPrimitive>,
    /// `(concave tier, placement)` of each of [`Self::tools`].
    pub placements: Vec<(usize, usize)>,
    /// How many leading entries of [`Self::planes`] are the rough's own preform planes
    /// (`StoneGeometryBuf::preform_plane_count`). The sink copies it with the planes into
    /// `RenderContext::active_preform_planes`.
    pub preform_planes: usize,
    /// Facet id -> full hover tooltip text (`facet_map::FacetMap::hover_text`), for every
    /// view mode. It is built on the worker from the same design as `pick`, so its facet ids
    /// always match the displayed frame.
    ///
    /// Shared and immutable: every frame of one stone and numbering holds the same
    /// allocation, so neither the worker nor the sink copies the table per frame.
    pub hover_text: Arc<Vec<String>>,
    /// Facet id -> owning flat tier (`facet_map::FacetMap::tier_of`) and owning concave
    /// tier, for every view mode, the Diagram included.
    pub facet_owners: Arc<FacetOwners>,
    /// The facet numbering of the stone drawn (`FacetTables::numbering`): the stamp the
    /// highlights and outlines read from this frame carry, so the worker applies them only
    /// to a stone numbered the same way.
    pub numbering: u64,
    /// The generation of the design the frame shows: `ReplanRequest::generation` for a planned
    /// frame, the last planned one carried on for a camera or highlight frame of the same
    /// stone, `0` for a stone that was never planned. Lets a real
    /// [`PreviewSink`] recognize a frame whose already-solved [`Self::solved`]
    /// masts still describe the LIVE design, and rebuild the tier table's rows
    /// from them directly instead of leaving that to a second, separately
    /// dispatched `Design::solve()`.
    pub generation: u64,
    /// `true` for a frame answering a [`super::request::RedrawRequest::Planned`]
    /// request (a fresh replan of the design); `false` for a `Reproject`/
    /// `UpdateFacetOverlay` frame, whose [`Self::generation`] is only the worker's
    /// LAST planned generation carried forward. The sink's out-of-order guard applies to
    /// planned frames only, since a redraw-only frame may trail the `solid_last_solved` mark.
    pub planned: bool,
    /// What the worker rasterized, for the harness's accepted-image diagnostics.
    #[cfg(feature = "ui-harness")]
    pub(crate) raster_request: crate::harness_support::SolidRasterRequest,
    /// The bounding radius of the mesh this frame drew, or [`DEFAULT_MESH_BOUNDING_RADIUS`]
    /// before anything has closed. The sink sizes the orbit camera's distance clamp from it.
    pub mesh_bounding_radius: f64,
    /// The mesh geometry and camera pose the rasterizer used, for the direct-manipulation
    /// handles. `None` only when no closed solid was ever built. The sink stores it with
    /// `pick`, so it describes the same pick buffer.
    pub geometry: Option<FrameGeometry>,
    /// The panel of a planned frame's design, from the PLAN worker; `None` for a camera or
    /// highlight frame and for a plan that built none. The findings of a design with concave
    /// tools follow through [`PreviewSink::apply_findings`].
    pub panel: Option<Box<SolvedPanel>>,
    /// The document and picture of the request this frame answers.
    pub token: PictureToken,
    pub(in crate::gui) presentation: Option<Arc<PresentationReceipt>>,
}

/// [`PreviewFrame::mesh_bounding_radius`]'s fallback before any arrangement has closed,
/// about the half-width of a round brilliant. Re-exported from `pleochroma_solid::preview`.
pub use pleochroma_solid::preview::DEFAULT_MESH_BOUNDING_RADIUS;
