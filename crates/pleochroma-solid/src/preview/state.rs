//! The pipeline's memory between requests: [`WorkerMemory`] with its [`DiagramMemory`] and
//! [`PlanState`], the shared [`Outlines`] and the generation ordering
//! ([`plan_supersedes`]).
//!
//! [`super::resolve`] turns one [`super::RedrawRequest`] into the state
//! [`super::render_request`] draws; everything it remembers lives here. The fields are
//! private to the crate's `preview` module and read through accessors.

use super::{
    codes::{ViewMode, ViewSerial},
    plan::set_palette,
    tables::FacetTables,
    types::{CameraPose, FacetOverlay, StoneGeometryBuf},
};
use crate::{
    diagram2d::{DiagramFrame, DiagramLayout, DiagramStyle, PanelKind},
    pick::PickBuffer,
    raster::{FontSource, SolidStyle},
    text::Typesetter,
};
use glam::Vec3;
use pleochroma::geometry::ToolPrimitive;
use std::{
    borrow::Cow,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
};

/// Largest per-component plane difference [`WorkerMemory::same_stone`] still treats as the
/// same stone: far above one `f32` ULP of round-trip noise, far below any real edit.
pub const SAME_STONE_EPSILON: f32 = 1e-5;

/// Publishes the display scale factor of the app's window to the `handle` a
/// [`WorkerMemory::with_display_scale`] reads, for the frames drawn from now on.
///
/// A value that is not a positive number is not published (the style keeps its own factor).
pub fn publish_display_scale(handle: &AtomicU32, scale: f32) {
    if scale.is_finite() && scale > 0.0 {
        handle.store(scale.to_bits(), Ordering::Relaxed);
    }
}

/// The first generation of the provisional range: a provisional frame's tag is this base plus
/// the revision of the provisional design it shows ([`provisional_generation`]).
///
/// The range ends one below `u64::MAX` (revision `u32::MAX`) and never reaches it, so every
/// real generation stays below it. This is the only provisional rule: the desktop, web and
/// mobile editors all stamp their provisional frames with it ([`plan_supersedes`] spells out
/// how it orders against real generations).
pub const PROVISIONAL_BASE: u64 = u64::MAX - (1 << 32);

/// The tag of a provisional frame whose design is at `revision`.
///
/// Every edit of the provisional design takes a new revision, so a frame still in flight when an edit lands
/// carries a tag that no longer names the design on screen.
#[must_use]
pub fn provisional_generation(revision: u32) -> u64 {
    PROVISIONAL_BASE + u64::from(revision)
}

/// Whether `generation` is a provisional tag (any revision).
#[must_use]
pub const fn is_provisional_generation(generation: u64) -> bool {
    generation >= PROVISIONAL_BASE && generation < u64::MAX
}

/// The revision a provisional tag carries; `None` for a real generation.
#[must_use]
pub fn provisional_revision(generation: u64) -> Option<u32> {
    // The range holds 2^32 values, so the offset of a member always fits.
    is_provisional_generation(generation)
        .then(|| u32::try_from(generation - PROVISIONAL_BASE).ok())
        .flatten()
}

/// Whether a frame stamped `frame_generation` is the picture of the provisional design at
/// `revision`: its tag is a provisional one carrying exactly that revision.
#[must_use]
pub fn frame_answers_revision(revision: u32, frame_generation: u64) -> bool {
    provisional_revision(frame_generation) == Some(revision)
}

/// Whether a planned frame of generation `candidate` may replace what the memory holds
/// from generation `held`.
///
/// The one ordering of generations, with the provisional range spelled out: a
/// provisional frame is the newest thing on screen whatever generation the memory holds, a
/// real frame always replaces a provisional one (the commit or the cancel that follows
/// it), and two real generations order numerically, an equal one counting as a redraw of
/// the same design. A frame that does not supersede is dropped before it touches the
/// memory.
#[must_use]
pub const fn plan_supersedes(candidate: u64, held: u64) -> bool {
    is_provisional_generation(candidate) || is_provisional_generation(held) || candidate >= held
}

/// Facet outlines an embedding app owns OUTSIDE the request stream: the Slice tool's
/// provisional tier and the tiers that follow a handle drag.
///
/// They cannot ride on [`super::RedrawRequest::UpdateFacetOverlay`] alone: every `Planned`
/// request rebuilds the whole [`SolidStyle`] (so it would drop them), and the request
/// gate is "latest wins", so an overlay update superseded by a `Reproject` or a
/// `Planned` request is lost outright. Read at draw time through the memory instead, every
/// request kind shows the newest value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outlines {
    /// Facet ids of the provisional slice tier (green).
    pub provisional: Vec<u32>,
    /// Facet ids of the tiers that follow a drag (orange).
    pub moved: Vec<u32>,
    /// The facet numbering the ids were read from ([`FacetTables::numbering`]); `None` is
    /// unstamped and always drawn. A stamped set is drawn only on a stone that numbers its
    /// facets the same way, so an outline never lands on another stone's facets.
    pub numbering: Option<u64>,
}

/// The handle an embedding app and the worker share: the app writes, the worker reads
/// at draw time. See [`Outlines`].
pub type SharedOutlines = Arc<Mutex<Outlines>>;

/// What the diagram needs besides the style and the tables: the index wheel and the layout.
///
/// Carried across a [`super::RedrawRequest::Reproject`], which has no `Design` to read the
/// gear from. The default, a 96-tooth gear, is the starting point before anything is
/// solved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct DiagramMemory {
    /// The index wheel's tooth count.
    pub gear_teeth: u32,
    /// The index wheel's offset in teeth (see [`crate::diagram2d::DiagramLayout::gear_index_offset`]).
    pub gear_index_offset: f64,
    /// The schedule's rotational symmetry order.
    pub symmetry_order: u32,
    /// The schedule's own mirror flag.
    pub mirror: bool,
    /// The enlarged panel: `None` is the ordinary three-column layout.
    pub enlarged_panel: Option<PanelKind>,
}

impl Default for DiagramMemory {
    fn default() -> Self {
        Self {
            gear_teeth: 96,
            gear_index_offset: 0.0,
            // Matches `pleochroma_cut_core::ScheduleMeta::standard_round_brilliant`:
            // 8-fold mirrored symmetry, a plausible starting point before any solve.
            symmetry_order: 8,
            mirror: true,
            enlarged_panel: None,
        }
    }
}

/// What the last planned frame decided about the stone on screen; a camera or highlight
/// frame keeps it, so it never turns a dimmed stone bright or drops the status line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct PlanState {
    /// The stone is not the current design's result (held over, or it does not close).
    pub dimmed: bool,
    /// The "Preview cannot be solved: ..." banner or the sentence naming the facets that do
    /// not close the stone (`... do not close the stone.`), if any.
    pub status: Option<String>,
}

/// What the last CLOSED stone's facet ids meant: the data a frame that falls back to the
/// held-over mesh draws with, since its facet ids are that stone's, not the current one's.
#[derive(Debug, Clone, Default)]
pub(super) struct ClosedStone {
    /// The tables of the closed stone.
    pub tables: Arc<FacetTables>,
    /// Highlights picked on this mesh while a differently numbered edit is open.
    pub overlay: FacetOverlay,
    /// Its facet flags.
    pub flagged: Vec<bool>,
    /// Its selected-tier flags.
    pub selected: Vec<bool>,
    /// Which of its facets are the rough's own.
    pub preform_facets: Vec<bool>,
    /// Which flat tiers its planes contain.
    pub visible_tiers: Option<Arc<Vec<bool>>>,
}

/// Everything the pipeline remembers from one request to the next, bundled into a single
/// value so [`super::render_request`] takes one `&mut` parameter.
///
/// A plain camera drag, zoom or pose-button redraw has no `Design` to replan against, so
/// it reuses the memory of the last real [`super::RedrawRequest::Planned`] rather than
/// reporting "nothing solved" or leaking a previous design's leftover style.
pub struct WorkerMemory {
    /// The last planned frame's facet-level style, undimmed (the dimming is
    /// [`Self::plan`]'s), with the highlights applied since. Before the first plan (a library
    /// row, a design just opened) it is [`SolidStyle::viewport`]: every frame of this memory is
    /// shown under a viewport's toolbar.
    pub(super) style: SolidStyle,
    /// The facet tables of the stone [`Self::stone`].
    pub(super) tables: Arc<FacetTables>,
    /// The gear and layout of the diagram.
    pub(super) diagram: DiagramMemory,
    /// A diagram frame the sink handed back ([`Self::recycle_diagram`]): the next Diagram
    /// draw resets it and reuses its buffers instead of allocating a frame.
    pub(super) spare_diagram: Option<DiagramFrame>,
    /// A pick buffer the sink handed back ([`Self::recycle_pick`]): the next Solid draw clears
    /// it in place instead of allocating a new one.
    pub(super) spare_pick: Vec<u32>,
    /// How many frames ran the solid raster (a probe: a Diagram frame runs none).
    pub(super) solid_passes: u64,
    /// The style buffers every Diagram frame refills in place instead of allocating them.
    pub(super) diagram_style: DiagramStyle,
    /// The tables [`Self::diagram_style`] holds the copies of (labels, index positions, meet
    /// pairs, tool blocks). A Diagram frame of the same tables copies none of them again.
    pub(super) diagram_tables: Option<Arc<FacetTables>>,
    /// How many times a Diagram frame copied the tables into the style (a probe).
    pub(super) diagram_table_copies: u64,
    /// The panel layout of the last Diagram frame, shared with its [`super::FrameGeometry`]:
    /// the next frame with the same layout hands out the same `Arc`.
    pub(super) layout: Option<Arc<DiagramLayout>>,
    /// The stone last drawn (planes plus tools), `None` before the very first request.
    pub(super) stone: Option<Arc<StoneGeometryBuf>>,
    /// The camera last rendered at -- what a [`super::RedrawRequest::UpdateFacetOverlay`]
    /// re-renders with. `None` only before the very first request.
    pub(super) camera: Option<CameraPose>,
    /// The size last rendered at.
    pub(super) size: Option<(u32, u32)>,
    /// The view mode last rendered in.
    pub(super) view_mode: ViewMode,
    /// When the view above was asked for: a frame carrying an older view never replaces it.
    pub(super) view_serial: ViewSerial,
    /// The generation of the last planned frame -- `0` before the very first one. Carried
    /// forward by the other request kinds.
    pub(super) generation: u64,
    /// What the last planned frame decided about the stone.
    pub(super) plan: PlanState,
    /// The data of the last stone that closed.
    pub(super) closed: Option<ClosedStone>,
    /// The outlines the embedding app sets out-of-band, stamped onto the style of EVERY
    /// frame at draw time. `None` leaves the style as the request produced it.
    pub(super) outlines: Option<SharedOutlines>,
    /// The raster height, in pixels, that the embedding app's own controls cover at the
    /// bottom edge of the picture; stamped onto every frame's style at draw time, like
    /// [`Self::outlines`]. `None`, or a stored `0`, leaves the style as the request
    /// produced it.
    pub(super) caption_inset: Option<Arc<AtomicU32>>,
    /// The display scale factor of the embedding app's window, as the bits of an `f32`; stamped
    /// onto the style of every Solid and Diagram frame at draw time, like
    /// [`Self::caption_inset`] ([`Self::with_display_scale`], [`publish_display_scale`]). `None`,
    /// or a stored value that is not a positive number, leaves the style's own factor.
    pub(super) display_scale: Option<Arc<AtomicU32>>,
    /// Which flat tiers the stone's planes contain when it was only partly cut (`None`:
    /// the finished stone). Carried forward by `Reproject`/`UpdateFacetOverlay` as long as
    /// the planes are the same, so every frame's [`super::FrameGeometry::visible_tiers`]
    /// describes the facet ids it holds.
    pub(super) visible_tiers: Option<Arc<Vec<bool>>>,
    /// Where the fonts of every frame's texts come from; `None` is the built-in fonts
    /// ([`Self::with_font_source`]).
    pub(super) font_source: Option<FontSource>,
    /// Whether the app draws in high contrast now ([`Self::with_theme`]); `None` leaves the
    /// palette the style came with.
    pub(super) theme: Option<fn() -> bool>,
}

impl Default for WorkerMemory {
    fn default() -> Self {
        Self {
            style: SolidStyle::viewport(),
            tables: Arc::default(),
            diagram: DiagramMemory::default(),
            spare_diagram: None,
            spare_pick: Vec::new(),
            solid_passes: 0,
            diagram_style: DiagramStyle::default(),
            diagram_tables: None,
            diagram_table_copies: 0,
            layout: None,
            stone: None,
            camera: None,
            size: None,
            view_mode: ViewMode::default(),
            view_serial: ViewSerial::default(),
            generation: 0,
            plan: PlanState::default(),
            closed: None,
            outlines: None,
            caption_inset: None,
            display_scale: None,
            visible_tiers: None,
            font_source: None,
            theme: None,
        }
    }
}

impl FacetOverlay {
    /// Apply only to a style whose facet ids match this overlay.
    pub(super) fn write_to(&self, style: &mut SolidStyle) {
        style.hovered = self.hovered;
        style.selected_facet = self.selected_facet;
        style.multi_selected.clone_from(&self.multi_selected);
        // The 3D-only outlines (slice tier, followers): the diagram draws neither.
        style.provisional.clone_from(&self.provisional);
        style.moved.clone_from(&self.moved);
    }
}

impl WorkerMemory {
    /// An empty memory sharing the app's `outlines` and `caption_inset` handles.
    #[must_use]
    pub fn with_shared(
        outlines: Option<SharedOutlines>,
        caption_inset: Option<Arc<AtomicU32>>,
    ) -> Self {
        Self {
            outlines,
            caption_inset,
            ..Self::default()
        }
    }

    /// This memory reading the display scale factor from the shared `handle` the app writes with
    /// [`publish_display_scale`], so every frame's text is sized for the window it is shown in.
    #[must_use]
    pub fn with_display_scale(mut self, handle: Arc<AtomicU32>) -> Self {
        self.display_scale = Some(handle);
        self
    }

    /// This memory drawing every text with fonts opened by `source` instead of the built-in
    /// ones. A carried value, not a global: a frame whose fonts do not open (a damaged font
    /// file) can be handed in, and its status line says why.
    #[must_use]
    pub const fn with_font_source(mut self, source: FontSource) -> Self {
        self.font_source = Some(source);
        self
    }

    /// This memory drawing every frame in the palette of the app's theme, asked for with
    /// `high_contrast` when the frame is drawn. A planned frame brings the palette of the time
    /// it was planned; a stone without a plan (a library row, a design just opened) has only
    /// this one.
    #[must_use]
    pub const fn with_theme(mut self, high_contrast: fn() -> bool) -> Self {
        self.theme = Some(high_contrast);
        self
    }

    /// Gives the remembered style the palette of the app's theme ([`Self::with_theme`]). Done
    /// in place, so a frame of an unchanged theme copies nothing.
    pub(super) fn follow_theme(&mut self) {
        if let Some(high_contrast) = self.theme {
            set_palette(&mut self.style, high_contrast());
        }
    }

    /// The font source the frames are drawn with.
    pub(super) fn font_source(&self) -> FontSource {
        self.font_source.unwrap_or(Typesetter::new)
    }

    /// Sets the display scale factor of the frames drawn from now on, for a memory that has no
    /// shared handle of its own (the single-threaded pipeline). A value that is not a positive
    /// number is ignored.
    pub fn set_display_scale(&mut self, scale: f32) {
        let handle = self
            .display_scale
            .get_or_insert_with(|| Arc::new(AtomicU32::new(0)));
        publish_display_scale(handle, scale);
    }

    /// The shared display scale factor, when the app published a usable one.
    fn published_display_scale(&self) -> Option<f32> {
        let scale = f32::from_bits(self.display_scale.as_ref()?.load(Ordering::Relaxed));
        (scale.is_finite() && scale > 0.0).then_some(scale)
    }

    /// Whether any stone was drawn yet.
    #[must_use]
    pub const fn has_stone(&self) -> bool {
        self.stone.is_some()
    }

    /// The stone last drawn (planes plus tools), `None` before the very first request.
    #[must_use]
    pub const fn geometry(&self) -> Option<&Arc<StoneGeometryBuf>> {
        self.stone.as_ref()
    }

    /// The facet tables of the stone last drawn.
    #[must_use]
    pub const fn tables(&self) -> &Arc<FacetTables> {
        &self.tables
    }

    /// The undimmed facet style of the stone last drawn, highlights included.
    #[must_use]
    pub const fn style(&self) -> &SolidStyle {
        &self.style
    }

    /// The camera last rendered at.
    #[must_use]
    pub const fn camera(&self) -> Option<CameraPose> {
        self.camera
    }

    /// The raster size last rendered at.
    #[must_use]
    pub const fn size(&self) -> Option<(u32, u32)> {
        self.size
    }

    /// The view mode last rendered in.
    #[must_use]
    pub const fn view_mode(&self) -> ViewMode {
        self.view_mode
    }

    /// The generation of the last planned frame.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// How many frames drew the solid raster since the memory was made: the probe that shows
    /// a Diagram frame makes no solid pass (a frame is one call of
    /// [`super::render_request`]).
    #[must_use]
    pub const fn solid_passes(&self) -> u64 {
        self.solid_passes
    }

    /// How many Diagram frames copied the facet tables into the diagram style since the
    /// memory was made: the probe that shows frames of the same tables copy them once.
    #[must_use]
    pub const fn diagram_table_copies(&self) -> u64 {
        self.diagram_table_copies
    }

    /// Whether the stone on screen is dimmed (held over or not closed).
    #[must_use]
    pub const fn is_dimmed(&self) -> bool {
        self.plan.dimmed
    }

    /// Hands back a diagram frame the sink no longer reads: the next Diagram draw resets it
    /// and reuses its buffers. Hand it back only after the frame that replaced it was
    /// delivered, so every buffer the app still reads stays alive until then.
    pub fn recycle_diagram(&mut self, frame: DiagramFrame) {
        self.spare_diagram = Some(frame);
    }

    /// Hands back the pick buffer of a frame the sink no longer reads: the next Solid draw
    /// clears and fills its allocation. Hand it back only after the frame that replaced it was
    /// delivered.
    ///
    /// The spare with the larger allocation is kept: the empty buffer a frame that drew no solid
    /// (a Diagram frame) hands back never replaces a real spare.
    pub fn recycle_pick(&mut self, pick: PickBuffer) {
        let pick = pick.into_pick();
        if pick.capacity() >= self.spare_pick.capacity() {
            self.spare_pick = pick;
        }
    }

    /// The `Arc` of `layout`: the one the last Diagram frame handed out while the layout is
    /// the same, else a new one that replaces it. A frame of the same stone and size copies
    /// no layout.
    pub(super) fn shared_layout(&mut self, layout: &DiagramLayout) -> Arc<DiagramLayout> {
        if let Some(held) = self.layout.as_ref().filter(|held| held.as_ref() == layout) {
            return Arc::clone(held);
        }
        let shared = Arc::new(layout.clone());
        self.layout = Some(Arc::clone(&shared));
        shared
    }

    /// The banner of the last planned frame, if any.
    #[must_use]
    pub fn status(&self) -> Option<&str> {
        self.plan.status.as_deref()
    }

    /// Whether `other` is the stone last rendered: planes within [`SAME_STONE_EPSILON`] per
    /// component, tools exactly. The stored planes are compared as they are, nothing is
    /// copied.
    ///
    /// The desktop's camera-follow `Reproject` carries planes round-tripped through
    /// `GpuFacetPlane::try_new`, whose `normalize()` is not idempotent in `f32`, so a normal
    /// can move by one ULP. An exact compare would read that as a new design and wipe the
    /// selection, hover and labels.
    #[must_use]
    pub fn same_stone(&self, other: &StoneGeometryBuf) -> bool {
        self.stone.as_deref().is_some_and(|stone| {
            same_stone(
                stored_planes(stone),
                &stone.tools,
                stored_planes(other),
                &other.tools,
            )
        })
    }

    /// Forgets everything that belongs to the stone shown until now, for a `Reproject` of
    /// another stone: the plan state, the facet tables, the highlights, the visible tiers
    /// and the generation. What belongs to the user's setup stays: the palette, the
    /// preform tint, the enlarged panel, the view and the shared handles. The last closed
    /// stone is kept, because the held-over mesh is still drawn with its own data.
    pub(super) fn reset_for_new_stone(&mut self) {
        let kept = std::mem::take(&mut self.style);
        self.style = SolidStyle {
            flagged: Vec::new(),
            selected: Vec::new(),
            hovered: None,
            selected_facet: None,
            multi_selected: Vec::new(),
            provisional: Vec::new(),
            moved: Vec::new(),
            facet_labels: Vec::new(),
            preform_facets: Vec::new(),
            ..kept
        };
        self.tables = Arc::default();
        self.diagram = DiagramMemory {
            enlarged_panel: self.diagram.enlarged_panel,
            ..DiagramMemory::default()
        };
        self.plan = PlanState::default();
        self.visible_tiers = None;
        self.generation = 0;
    }

    /// Clears the current stone and the last closed stone while keeping the view setup.
    pub(super) fn forget_document(&mut self) {
        self.reset_for_new_stone();
        self.stone = None;
        self.closed = None;
    }

    /// Advances to an equivalent viewport request without redrawing the current view.
    pub fn adopt_view_slot(&mut self, view: super::ViewSlot) {
        self.adopt_view(view.camera, view.size, view.view_mode, view.serial);
    }

    /// Adopts a view unless the memory already holds a newer one.
    pub(super) fn adopt_view(
        &mut self,
        camera: CameraPose,
        size: (u32, u32),
        view_mode: ViewMode,
        serial: ViewSerial,
    ) {
        if serial >= self.view_serial || self.camera.is_none() {
            self.camera = Some(camera);
            self.size = Some(size);
            self.view_mode = view_mode;
            self.view_serial = serial;
        }
    }

    /// The tables of the mesh drawn: the current stone's when it `closes`, else those of
    /// the last closed stone the held-over mesh belongs to.
    pub(super) fn drawn_tables(&self, closes: bool) -> Arc<FacetTables> {
        if closes {
            return Arc::clone(&self.tables);
        }
        self.closed
            .as_ref()
            .map_or_else(Arc::default, |closed| Arc::clone(&closed.tables))
    }

    /// The visible tiers of the mesh drawn (see [`Self::drawn_tables`]).
    pub(super) fn drawn_visible_tiers(&self, closes: bool) -> Option<Arc<Vec<bool>>> {
        if closes {
            return self.visible_tiers.clone();
        }
        self.closed
            .as_ref()
            .and_then(|closed| closed.visible_tiers.clone())
    }

    /// The numbering stamp of the stone last drawn.
    pub(super) fn numbering(&self) -> u64 {
        self.tables.numbering()
    }

    /// Notes the current stone as the last closed one.
    pub(super) fn note_closed(&mut self) {
        self.closed = Some(ClosedStone {
            tables: Arc::clone(&self.tables),
            overlay: FacetOverlay::default(),
            flagged: self.style.flagged.clone(),
            selected: self.style.selected.clone(),
            preform_facets: self.style.preform_facets.clone(),
            visible_tiers: self.visible_tiers.clone(),
        });
    }

    /// The style a frame is drawn with: the remembered style (or, for the held-over mesh,
    /// that stone's own flags), dimmed when the stone is not current, with the app-owned
    /// outlines and caption inset stamped on.
    ///
    /// `held_over_mesh` is set when the mesh drawn is the last closed one and not the
    /// current stone: its facet ids are the closed stone's, so the facet flags and the
    /// preform count come from there. A different numbering uses only highlights picked
    /// on the held-over mesh.
    ///
    /// The remembered style is borrowed as it is; it is copied only when something in it has
    /// to change: a dimmed or held-over frame, or a stamp that differs from what the style
    /// holds.
    pub(super) fn display_style(&self, held_over_mesh: bool) -> Cow<'_, SolidStyle> {
        let mut style = Cow::Borrowed(&self.style);
        let mut numbering = self.numbering();
        if held_over_mesh {
            let none = ClosedStone::default();
            let closed = self.closed.as_ref().unwrap_or(&none);
            numbering = closed.tables.numbering();
            let style = style.to_mut();
            if numbering != self.numbering() {
                closed.overlay.write_to(style);
            }
            style.flagged.clone_from(&closed.flagged);
            style.selected.clone_from(&closed.selected);
            style.preform_facets.clone_from(&closed.preform_facets);
        }
        if held_over_mesh || self.plan.dimmed {
            dim_style(style.to_mut());
        }
        self.stamp_outlines(&mut style, numbering);
        self.stamp_caption_inset(&mut style);
        if let Some(scale) = self.published_display_scale()
            && style.display_scale != scale
        {
            style.to_mut().display_scale = scale;
        }
        style
    }

    /// Copies the shared [`Outlines`] (if any, and if they number their facets like the
    /// stone drawn, `numbering`) over `style`'s `provisional` and `moved` sets, when they
    /// differ.
    fn stamp_outlines(&self, style: &mut Cow<'_, SolidStyle>, numbering: u64) {
        let Some(shared) = &self.outlines else {
            return;
        };
        let outlines = shared.lock().unwrap_or_else(PoisonError::into_inner);
        let (provisional, moved): (&[u32], &[u32]) = if outlines
            .numbering
            .is_none_or(|stamped| stamped == numbering)
        {
            (&outlines.provisional, &outlines.moved)
        } else {
            (&[], &[])
        };
        if style.provisional != provisional || style.moved != moved {
            let style = style.to_mut();
            style.provisional.clear();
            style.provisional.extend_from_slice(provisional);
            style.moved.clear();
            style.moved.extend_from_slice(moved);
        }
    }

    /// `style` with the shared [`Self::caption_inset`] (if set and non-zero) as its
    /// [`SolidStyle::orientation_caption_bottom_inset`]. A style whose caption is at the
    /// top-left corner (`None`) stays there.
    fn stamp_caption_inset(&self, style: &mut Cow<'_, SolidStyle>) {
        let covered = self
            .caption_inset
            .as_ref()
            .map_or(0, |shared| shared.load(Ordering::Relaxed));
        if covered > 0
            && style.orientation_caption_bottom_inset.is_some()
            && style.orientation_caption_bottom_inset != Some(covered)
        {
            style.to_mut().orientation_caption_bottom_inset = Some(covered);
        }
    }
}

/// The planes of `stone` as `(normal, offset)` with `n . x <= m`, read off the stored planes
/// one by one (the allocation-free [`StoneGeometryBuf::halfspaces`]).
pub(super) fn stored_planes(
    stone: &StoneGeometryBuf,
) -> impl ExactSizeIterator<Item = (Vec3, f32)> + '_ {
    stone
        .planes
        .iter()
        .map(|plane| (Vec3::from_array(plane.normal), -plane.d))
}

/// Whether two stones are the same within [`SAME_STONE_EPSILON`]: equal tools, planes
/// within the tolerance per component.
#[must_use]
pub(super) fn same_stone(
    planes_a: impl ExactSizeIterator<Item = (Vec3, f32)>,
    tools_a: &[ToolPrimitive],
    planes_b: impl ExactSizeIterator<Item = (Vec3, f32)>,
    tools_b: &[ToolPrimitive],
) -> bool {
    tools_a == tools_b
        && planes_a.len() == planes_b.len()
        && planes_a.zip(planes_b).all(|((ln, lm), (rn, rm))| {
            (lm - rm).abs() <= SAME_STONE_EPSILON
                && (ln - rn).abs().max_element() <= SAME_STONE_EPSILON
        })
}

/// Dims `style` for a held-over solid that is not this frame's fresh result,
/// using flatter, greyed base shading to read as visibly not current.
/// Keeps every facet-overlay field untouched.
pub(super) const fn dim_style(style: &mut SolidStyle) {
    style.base_color = [120, 122, 128];
    style.ambient = 0.4;
    style.diffuse = 0.35;
}
