//! Mouse-driven direct manipulation on the Solid view: the angle, depth and index drag
//! handles of the selected facet and the Slice tool, with the desktop's behaviour.
//!
//! The math (projection, handle placement, hit-testing, snapping, wording, the
//! throttled-value decisions, the provisional slice tier) lives in
//! `pleochroma_editor::manipulate`, shared with the desktop; this module is the web
//! wiring around it.
//!
//! # The pick frame
//!
//! Everything from the math side is in the **pick frame**: pixels of the solid raster
//! (which is also its pick buffer). The raster is shown with `image-fit: contain`, so a
//! logical pointer position is mapped through the same placement the `Image` is drawn
//! with (`pleochroma_solid::preview::view::ContainFit`), unclamped, and the handles are
//! mapped back the same way to be drawn.
//!
//! # How a drag reaches the design
//!
//! `solid.slint` routes the pointer to the `ManipulateModel` callbacks:
//!
//! 1. `handle-hit-test` / `handle-hover` ([`place`]): map the pointer to the pick frame,
//!    hit-test it against the handle layout of the last frame, light the handle and word
//!    the hint.
//! 2. `drag-begin` ([`drag`]): a [`DragStart`](pleochroma_editor::manipulate::DragStart)
//!    (start angle from the design, start mast from the last planned frame, the layout)
//!    and an ended coalescing run, so the gesture is its own undo step.
//! 3. `drag-move`: `drag_value` posts an `EditIntent::DragTier` into a single-slot queue
//!    ([`queue`]) that drains once per 16 ms, so a burst of pointer moves costs ONE
//!    apply/replan per frame.
//! 4. The drain applies the value through `EditorSession::{set_tier_angle,
//!    pin_tier_mast, rotate_tier_indices}` (coalescing edits on one gesture clock), tells
//!    the app the design changed and asks the views for a replan; the frame that comes
//!    back re-places the handles' feedback (the tiers that follow the drag are outlined).
//! 5. `drag-end` flushes the newest pointer value, ends the coalescing run, saves and
//!    toasts; `drag-cancel` undoes the gesture's one step.
//!
//! # Slice mode
//!
//! [`slice`] adds the Slice tool on top of the same session: a mouse line becomes a
//! PROVISIONAL tier (never in the `EditorSession`, never in the undo history) that the
//! views render by planning the committed design plus that tier under the reserved
//! provisional tag of the session's revision. Such frames never touch the views' solve cache;
//! the handles attach to the provisional facet and a drag on it edits the session's
//! design clone in place. Keep is the one `Edit::AddTier` (one undo step); Discard drops
//! the session.
//!
//! # Pick mode
//!
//! [`pick`] adds the pick mode on top of the same session: the corner the selected tier is
//! cut to is clicked (or walked to with the arrow keys and Enter) in the Solid view. Arming
//! parks the Cut slider on the stone before the tier and hides the handles; every landed
//! frame re-places the corner rings; [`expire`] ends the mode when the selection, the
//! design, the Cut slider or the view moved on. While armed, the lit ring's facets take the
//! place of the multi-selection outline ([`pick_outline`]) and the Meet Point row
//! ([`pick::publish_row`]) follows the selected tier. The logic is
//! `pleochroma_editor::manipulate::pick_mode`.
//!
//! # Crystal Axis handles
//!
//! [`axis_drag`] drags the Crystal Axis (or a biaxial stone's Second Axis) handle drawn by
//! the overlay in the Render, Solid and Diagram views: a press on a handle starts one
//! `AxisDrag`, the 16 ms queue applies the turn through the shared `crystal_axis` rules as
//! one coalescing edit (`AXIS_DRAG_COALESCE_KEY`), release raises `CRYSTAL_AXIS_DRAGGED` and
//! Escape undoes the gesture's one step and raises `CRYSTAL_AXIS_DRAG_CANCELLED`. Its
//! pointer events come from `CrystalAxisModel` (`pressed`, `hover`, `drag-move`, `drag-end`,
//! `drag-cancel`, `hover-left`), whose placement and shared math are in
//! `pleochroma_editor::manipulate::crystal_axis`.
//!
//! # Where it hooks into the views
//!
//! - [`frame_landed`], from `refresh` after every shown frame: re-places the handles, or
//!   mid-drag refreshes the "follows your drag" feedback, and syncs the provisional
//!   outline; then `pick::frame_landed` re-places the pick-mode rings and publishes the
//!   Meet Point row;
//! - [`expire`], from `refresh` before it looks at the app: a provisional slice cannot
//!   outlive an edit of the committed design or a change of the selected tier, and pick
//!   mode cannot outlive any change of the design, the selection, the Cut slider or the
//!   view;
//! - [`pick_outline`], read by `refresh`: the facet outline of the armed pick mode's lit
//!   ring in place of the multi-selection;
//! - `refresh::replan_now` plans the provisional design instead of the committed one
//!   while a session exists.

mod axis_drag;
mod drag;
pub(super) mod pick;
mod place;
mod queue;
mod slice;

use super::{VIEWS, state::ViewsState};
use crate::{AppWindow, ManipulateModel, SolidModel, app::Ctx};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::manipulate::{
    ActiveDrag, GestureAnchor, GestureSamples, HandleKind, HandleTarget, ProvisionalSlice,
    crystal_axis::AxisDrag, pick_mode::PickSession, selection_hint::SelectionContext,
    target::masts_of_generation,
};
use pleochroma_solid::facet_map::FacetMap;
use slint::ComponentHandle;
use std::{collections::BTreeSet, rc::Rc, sync::Arc};

pub use place::{fit_of, frame_landed, handles_resized};

/// Ends the tools whose session cannot outlive the world they were started in: the
/// provisional slice ([`slice::expire`]), then pick mode ([`pick::expire`]).
pub fn expire(ctx: &Ctx) {
    slice::expire(ctx);
    pick::expire(ctx);
}

/// The armed pick session: its number and the tier it picks for (`None` while pick mode is
/// off).
///
/// The number differs for every arming, so whatever acts later on an armed mode can tell
/// whether it is still the one it saw.
pub fn pick_session() -> Option<(u64, usize)> {
    with_views(|views| {
        let mode = views.manip.pick.mode.as_ref()?;
        Some((views.manip.pick_serial, mode.armed().tier))
    })
}

/// The facets to outline in place of the multi-selection while pick mode is armed: the lit
/// ring's facets (`None` while the mode is off).
pub fn pick_outline(views: &ViewsState) -> Option<Vec<u32>> {
    views
        .manip
        .pick
        .mode
        .as_ref()
        .map(|_| views.manip.pick_outline.clone())
}

/// The [`FacetMap`] of one solve-cache revision, kept so a stream of camera frames does not
/// rebuild it.
struct CachedFacetMap {
    /// `ViewsState::cache_rev` it was built for.
    rev: u64,
    map: Rc<FacetMap>,
}

/// What a provisional replan plans: the session's design and what it chains from.
pub struct ProvisionalPlan {
    /// The committed design plus the provisional tier.
    pub design: Arc<Design>,
    /// The masts to chain from (`None`: a full solve).
    pub last_solved: Option<Vec<SolvedTier>>,
    /// The tiers to re-solve when chaining.
    pub dirty: BTreeSet<usize>,
    /// The provisional tag the replan is stamped with: it carries the session's revision.
    pub generation: u64,
}

/// The direct-manipulation tools' state (one per page, inside `ViewsState`).
#[derive(Default)]
pub struct ManipState {
    /// The last clicked Solid facet (the desktop's `selected_facet_id`): the facet the
    /// handles sit on. Forgotten as soon as another tier is selected, the stone is renumbered
    /// or the design is replaced (`ViewsState::forget_picked_facet`).
    remembered_facet: Option<u32>,
    /// Where the handles are drawn now; `None` while they are hidden.
    target: Option<HandleTarget>,
    facet_map: Option<CachedFacetMap>,
    /// The handle under the pointer (no drag in progress).
    hovered: Option<HandleKind>,
    /// Whether `ManipulateModel.hint-text` currently holds OUR hover hint (so hiding the
    /// handles clears it without wiping a hint another tool wrote).
    hover_hint_active: bool,
    /// What the handles last sat on and offered the selection hint for. `None` while they
    /// are hidden.
    selection_context: Option<SelectionContext>,
    /// The gesture in progress, if any.
    drag: Option<ActiveDrag>,
    /// The gesture numbers: only the gesture that posted a queued drag sample takes it.
    samples: GestureSamples,
    /// The Crystal Axis handle drag in progress, if any.
    axis_drag: Option<AxisDrag>,
    /// The session generation after the axis drag's last applied edit (`None` before its
    /// first one): Escape undoes the gesture's step only while it is still the newest.
    axis_drag_generation: Option<u64>,
    /// The document and generation the axis drag's press found: a change that is not the
    /// drag's own stops it.
    axis_drag_anchor: GestureAnchor,
    /// The view tab the axis drag started in.
    axis_drag_tab: i32,
    /// The lesson and step the axis drag started in.
    axis_drag_step: (slint::SharedString, i32),
    /// Whether `ManipulateModel.hint-text` holds the Crystal Axis handle's hint.
    axis_hint_active: bool,
    /// The Slice tool's line gesture: where the press started (logical).
    slice_gesture: Option<(f32, f32)>,
    /// The provisional slice tier, if there is one.
    provisional: Option<ProvisionalSlice>,
    /// The revision the next session starts at: one past where the last one ended.
    revision_floor: u32,
    /// The tier selected when the session began; a change of it ends the session.
    provisional_selected: Option<usize>,
    /// The Cut slider value the resting hint was last worded for.
    last_cutoff: Option<i32>,
    /// Lesson events that became true while the views were borrowed; `refresh` raises them
    /// once every borrow is released ([`Self::take_due_events`]).
    due_events: Vec<&'static str>,
    /// The pick mode's state: the armed mode, the corner cache and the row stamp.
    pub pick: PickSession,
    /// How many times this page armed pick mode: tells a session from the one before it.
    pick_serial: u64,
    /// The facet ids outlined for the lit ring while pick mode is armed.
    pub pick_outline: Vec<u32>,
}

impl ManipState {
    /// The lesson events to raise now, in the order they came due.
    pub fn take_due_events(&mut self) -> Vec<&'static str> {
        std::mem::take(&mut self.due_events)
    }

    /// Whether a provisional slice exists right now (facet clicks select nothing then).
    #[must_use]
    pub const fn has_provisional(&self) -> bool {
        self.provisional.is_some()
    }

    /// Remembers the Solid facet a click landed on (`None`: the click missed).
    pub const fn remember_facet(&mut self, facet: Option<u32>) {
        self.remembered_facet = facet;
    }

    /// What the next provisional replan plans -- see `ProvisionalSlice::replan_chain`.
    /// `committed` is the views' solve cache as `(generation, masts)`; it is chained from only
    /// when it was solved for the session's own base design.
    #[must_use]
    pub fn provisional_inputs(
        &self,
        committed: Option<(u64, &[SolvedTier])>,
    ) -> Option<ProvisionalPlan> {
        let slice = self.provisional.as_ref()?;
        let committed_masts =
            masts_of_generation(committed, slice.tier_index, slice.base_generation);
        let (last_solved, dirty) = slice.replan_chain(committed_masts);
        Some(ProvisionalPlan {
            design: Arc::clone(&slice.design),
            last_solved,
            dirty,
            generation: slice.generation(),
        })
    }

    /// Hands the solved masts of a provisional frame stamped `generation` to the session, if
    /// the frame is the picture of the design as it is now.
    pub fn note_provisional_masts(&mut self, generation: u64, masts: Vec<SolvedTier>) {
        if let Some(slice) = self.provisional.as_mut()
            && slice.answers(generation)
        {
            slice.note_masts(masts);
        }
    }

    /// Makes `session` the provisional slice, at a revision no earlier session has held.
    fn begin_provisional(&mut self, session: ProvisionalSlice) {
        let revision =
            ProvisionalSlice::next_revision(self.provisional.as_ref(), self.revision_floor);
        self.provisional = Some(session.with_revision(revision));
    }

    /// Takes the provisional slice out, remembering where its revisions ended.
    fn end_provisional(&mut self) -> Option<ProvisionalSlice> {
        let session = self.provisional.take()?;
        self.revision_floor = session.successor_revision();
        Some(session)
    }
}

/// Wires every `ManipulateModel` callback. Call once, from `views::wire`.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    place::wire(ui, ctx);
    drag::wire(ui, ctx);
    axis_drag::wire(ui, ctx);
    slice::wire(ui, ctx);
    pick::wire(ui, ctx);
}

/// Writes `text` into the hint line under the toolbar.
fn set_hint(ui: &AppWindow, text: &str) {
    ui.global::<ManipulateModel>().set_hint_text(text.into());
}

/// The Cut slider's value (`-1`: the whole design).
fn cutoff(ui: &AppWindow) -> i32 {
    ui.global::<SolidModel>().get_tier_cutoff()
}

/// Runs `f` on the views' state.
fn with_views<R>(f: impl FnOnce(&mut ViewsState) -> R) -> R {
    VIEWS.with(|cell| f(&mut cell.borrow_mut()))
}
