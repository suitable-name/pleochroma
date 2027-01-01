//! What the views keep between frames: the pipeline, the solve cache it chains
//! from, the last frame's pick buffers and tables, and the signature of the app
//! state the frame reflects.
//!
//! [`Seen`], [`view_mode_for_tab`] and the Diagram hand-back ([`keep_diagram`]) live in
//! `pleochroma_web_core::views_state`, where they are tested; they are re-exported here so the
//! page's call sites stay.

use super::manip::ManipState;
use crate::AppWindow;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::{manipulate::crystal_axis::AxisLines, surface_finish::PlacedMark};
use pleochroma_solid::{
    diagram2d::DiagramFrame,
    preview::{
        FacetOverlay, FacetTables, FrameGeometry, PickBuffer, PreviewPipeline, camera::OrbitDrag,
        view::ContainFit,
    },
};
use pleochroma_web_core::solid_refresh::ReplacementTracker;
pub use pleochroma_web_core::views_state::{
    PreviewNotice, Seen, keep_diagram, keep_pick, view_mode_for_tab,
};
use std::{rc::Rc, sync::Arc};

/// A design previewed on the stone instead of the open design: a Design Paths preview
/// (`editor::paths`) or a Trials row preview (`editor::trials`), carrying the design and the
/// masts it was solved with.
pub struct Candidate {
    /// The previewed design.
    pub design: Rc<Design>,
    /// The solved masts of `design`, aligned with its tiers.
    pub masts: Vec<SolvedTier>,
    /// Whether the candidate's first shown frame raises `PATHS_PREVIEWED` (a Design Paths
    /// preview) or no lesson event (a Trials row preview).
    pub notice: PreviewNotice,
    /// Whether a frame of this candidate was shown already.
    pub announced: bool,
}

/// The views' state (one per page, in `super::VIEWS`).
#[derive(Default)]
pub struct ViewsState {
    /// The planner/rasterizer and its memory (the desktop RENDER worker's state).
    pub pipeline: PreviewPipeline,
    /// The mounted view's logical size (both tabs fill the same main area).
    pub view_size: (f32, f32),
    /// The design and masts the last planned frame came from (the desktop's
    /// `solid_last_solved`, keyed by the design itself so the next edit's dirty
    /// tiers can be diffed).
    pub cache: Option<(Arc<Design>, Vec<SolvedTier>)>,
    /// Bumped whenever [`Self::cache`] is replaced, so anything derived from it (the
    /// direct-manipulation tools' facet map) knows when to rebuild.
    pub cache_rev: u64,
    /// The design generation [`Self::cache`] describes.
    pub cache_generation: u64,
    /// The geometry of the mesh the last frame was drawn from, with the pose and size
    /// the raster used: what the drag handles are placed and hit-tested with.
    pub geometry: Option<FrameGeometry>,
    /// The generation the last frame reflects (a provisional tag for a Slice
    /// tool frame).
    pub frame_generation: u64,
    /// Whether the last frame shows a stone held over from an earlier solve (or the last
    /// closed stone): the drag handles are hidden on it.
    pub held_over: bool,
    /// The direct-manipulation tools' state (`super::manip`).
    pub(super) manip: ManipState,
    /// The cutting-order limit of the stone Cutting Mode shows: `Some(k)` draws the stone
    /// after the first `k` steps and wins over the Cut slider; `None` leaves the slider in
    /// charge (see `super::show_cut_step`).
    pub cut_steps: Option<usize>,
    /// The preview candidate: while set, the views draw this design from its masts instead
    /// of the open design (`super::show_candidate`, `super::end_candidate`).
    pub candidate: Option<Candidate>,
    /// What the last frame reflects; `None` before the first one.
    pub seen: Option<Seen>,
    /// A replan is owed regardless of [`Seen`] (the Slice tool changed its provisional tier).
    pub force_replan: bool,
    /// The design replacement the frames reflect (`WebApp::design_epoch`) and the generations
    /// a solve was already requested for (once each).
    pub replacements: ReplacementTracker,
    /// The hover/click/multi-select highlight, merged (the desktop's
    /// `FACET_OVERLAY`).
    pub overlay: FacetOverlay,
    /// [`Self::overlay`] changed since the last frame (hover, click).
    pub overlay_dirty: bool,
    /// The last frame's solid pick buffer.
    pub pick: Option<PickBuffer>,
    /// The last Diagram frame (its pick, tooth and panel buffers).
    pub diagram: Option<DiagramFrame>,
    /// The facet tables (hover text, owning tier) of the mesh the last frame drew.
    pub tables: Arc<FacetTables>,
    /// The orbit drag in progress (which way up the picture was at its first step).
    pub orbit_drag: Option<OrbitDrag>,
    /// The clicked facet of the current numbering in Solid.
    pub(super) solid_pick: Option<u32>,
    /// The clicked facet of the current numbering in Diagram.
    pub(super) diagram_pick: Option<u32>,
    /// The pointer's last reported position in the active view, with the Diagram flag.
    pub(super) pointer: Option<(bool, (f32, f32))>,
    /// The shown solid's bounding radius (zoom clamp, "Fit"); `0.0` before the
    /// first frame -- read it through [`Self::radius`].
    pub bounding_radius: f64,
    /// The Show Surface Finish marks last written into `SurfaceModel` and the letterbox they
    /// were mapped through (`None` while nothing is drawn), so a refresh that computes the
    /// same marks writes nothing.
    pub surface_marks: Option<(ContainFit, Vec<PlacedMark>)>,
    /// The Crystal Axis overlay's last placed lines in the view's logical coordinates (the
    /// Diagram view's unzoomed ones), `None` while nothing is drawn: what the handles' hit
    /// test reads (`super::manip::axis_drag`; the lines themselves are placed by
    /// `super::axis_overlay`).
    pub axis_lines: Option<AxisLines>,
}

impl ViewsState {
    /// Clears the old frame's input and labels when New, Open or Load replaces the design.
    pub(super) fn observe_design(&mut self, epoch: u64, ui: Option<&AppWindow>) {
        if self.replacements.observe(epoch, &mut self.pipeline) {
            self.forget_design();
            if let Some(ui) = ui {
                super::input::refresh_readouts(ui, self);
            }
        }
    }

    /// Drops the solve cache, preview candidate, pick tables and input of the old design.
    fn forget_design(&mut self) {
        self.cache = None;
        self.cache_rev += 1;
        self.cache_generation = 0;
        self.geometry = None;
        self.frame_generation = 0;
        self.held_over = false;
        self.seen = None;
        self.force_replan = false;
        self.candidate = None;
        self.forget_picked_facet();
        self.overlay = FacetOverlay::default();
        self.overlay_dirty = false;
        self.pick = None;
        self.diagram = None;
        self.tables = Arc::default();
        self.orbit_drag = None;
        self.pointer = None;
        self.bounding_radius = 0.0;
        self.surface_marks = None;
        self.axis_lines = None;
    }

    /// Forgets the facet clicked last: its light, its label in both readouts and the facet the
    /// drag handles sit on.
    pub const fn forget_picked_facet(&mut self) {
        self.overlay.selected_facet = None;
        self.manip.remember_facet(None);
        self.solid_pick = None;
        self.diagram_pick = None;
    }

    /// The current label of the clicked facet, if it is still in this numbering.
    pub(super) fn facet_text(&self, facet: Option<u32>) -> String {
        facet
            .and_then(|id| self.tables.hover_text.get(id as usize))
            .cloned()
            .unwrap_or_default()
    }

    /// Drops picks that the incoming facet table no longer describes.
    pub(super) fn retain_picks(&mut self, tables: &FacetTables) {
        let exists = |id: &u32| tables.hover_text.get(*id as usize).is_some();
        self.solid_pick = self.solid_pick.filter(exists);
        self.diagram_pick = self.diagram_pick.filter(exists);
        self.overlay.hovered = self.overlay.hovered.filter(exists);
        if self.overlay.selected_facet.is_some_and(|id| !exists(&id)) {
            self.overlay.selected_facet = None;
            self.manip.remember_facet(None);
        }
    }

    /// Another tier was selected: a facet picked on a tier other than `tier` is no pick any
    /// more. Says whether it dropped one.
    pub fn follow_selected_tier(&mut self, tier: Option<usize>) -> bool {
        let Some(facet) = self.overlay.selected_facet else {
            return false;
        };
        let owner = self.tables.facet_tier.get(facet as usize).copied().flatten();
        if owner == tier {
            return false;
        }
        self.forget_picked_facet();
        self.overlay_dirty = true;
        true
    }

    /// Keeps `frame` as the Diagram the pick buffers are read from, handing the one it
    /// replaces back to the pipeline ([`keep_diagram`]).
    pub fn keep_diagram(&mut self, frame: Option<DiagramFrame>) {
        keep_diagram(&mut self.pipeline, &mut self.diagram, frame);
    }

    /// Keeps `pick` as the Solid pick buffer lookups read, handing the one it replaces back to
    /// the pipeline ([`keep_pick`]).
    pub fn keep_pick(&mut self, pick: PickBuffer) {
        keep_pick(&mut self.pipeline, &mut self.pick, pick);
    }

    /// The shown solid's bounding radius, or the desktop's default before any
    /// frame (`DEFAULT_MESH_BOUNDING_RADIUS`).
    #[must_use]
    pub fn radius(&self) -> f64 {
        if self.bounding_radius > 0.0 {
            self.bounding_radius
        } else {
            pleochroma_solid::preview::DEFAULT_MESH_BOUNDING_RADIUS
        }
    }
}
