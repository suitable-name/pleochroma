//! Mouse-driven direct manipulation of the Solid viewport's selected facet: the angle,
//! depth and index drag handles.
//!
//! The math (projection, handle placement, hit-testing, snapping, wording) lives in
//! `pleochroma_editor::manipulate` and is shared with the web app; this module is the
//! desktop wiring around it.
//!
//! # How a drag reaches the design
//!
//! `solid_viewport.slint` routes the pointer to [`ManipulateModel`]'s callbacks:
//!
//! 1. `handle_hit_test` / `handle_hover` ([`handles`]): map the logical pointer to the
//!    raster's pick frame, `manipulate::hit_test` it against the handle layout of the
//!    last frame, light the handle and word the hint.
//! 2. `drag_begin` ([`drag`]): snapshots a
//!    [`DragStart`](pleochroma_editor::manipulate::DragStart) (start angle from the design,
//!    start mast from `solid_last_solved`, the layout) and
//!    ends any coalescing run so the gesture is its own undo step.
//! 3. `drag_move`: `manipulate::drag_value` -> `EditIntent::DragTier` posted into an
//!    [`EditIntentQueue`](super::edit_intent::EditIntentQueue), so a burst of pointer moves
//!    costs ONE apply/replan per 16 ms.
//! 4. The queue's drain applies the value through the shared `gesture::apply_step`
//!    (coalescing edits on one gesture clock), refreshes the panel and submits a replan;
//!    the live re-solve lands as a normal solid-preview frame. A design that is no longer
//!    the one the gesture started on stops it.
//! 5. `drag_end` flushes the newest pointer value and closes the gesture
//!    (`ActiveDrag::finish`); `drag_cancel` undoes the gesture's one step.
//!
//! # Slice mode
//!
//! [`slice`] adds the "Slice" tool on top of the same session: a mouse line becomes a
//! PROVISIONAL tier (never in `EditorState`, never in the undo history) that is rendered
//! by submitting a replan of the committed design plus that tier under a reserved
//! provisional generation (`ProvisionalSlice::generation`). The sink keeps such frames out of
//! `solid_last_solved`, the tier table and the path tracer's planes
//! ([`frame_updates_mast_cache`]); the three handles attach to the provisional facet and
//! a drag on it edits the session's design clone in place, with no history entry and no
//! toast. Keep is the one `Edit::AddTier` (one undo step); Discard drops the session.
//! [`on_frame_landed`] receives every frame's generation: a frame of the committed design
//! landing over a live session makes the session re-render itself, and a design that
//! moved on discards it (see `slice`'s "Keeping the provisional picture on screen").
//!
//! # The Diagram view
//!
//! [`diagram`] puts the same three handles on the 2D Diagram view's panels. The handle
//! layout comes from `pleochroma_editor::manipulate::diagram2d` and the panel layout the
//! diagram frame carried out through [`FrameGeometry`]. The drag uses the same path
//! (`drag_begin` / `drag_move` through the
//! [`EditIntentQueue`](super::edit_intent::EditIntentQueue), one undo step, Escape
//! cancels), except that the index handle turns the tier about the
//! panel centre (`ActiveDrag::rotation`). The pointer coordinates the view hands over
//! there are UNZOOMED (see `diagram`'s own doc). The Slice tool is not offered in the
//! Diagram view.
//!
//! # Staying cheap
//!
//! [`on_frame_landed`] runs after EVERY solid-preview frame (an orbit produces dozens a
//! second). It reads a few locks, compares the traced stone with the one the Stone tab shows,
//! places the handles, the axis lines and the surface marks, and works out the rest only when
//! the design, its solve or the stone changed. It reuses one cached
//! [`FacetMap`](crate::gui::solid_preview::facet_map::FacetMap) until the design or the
//! solved masts change. While a drag is active the handles are left exactly where the drag
//! started (the pixel-to-value mapping is fixed for the gesture) and only the "follows your
//! drag" feedback is refreshed.

mod crystal_axis_overlay;
mod diagram;
mod drag;
mod handles;
#[cfg(feature = "ui-harness")]
mod harness_explain;
mod live_crystal_axis;
mod meet_pick;
mod slice;
mod surface_overlay;
#[cfg(feature = "ui-harness")]
pub use harness_explain::{
    handles_hidden_reason, land_solid_frame, meet_pick_report, shown_cut_tiers, solid_stone_bounds,
};
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_large_handles;

use crate::{
    CrystalAxisModel, MainWindow, ManipulateModel, SolidPreviewModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            edit_intent::{EditIntent, EditIntentQueue},
            state::EditorState,
            view::SolidLastSolved,
        },
        render::crystal_axis_ui::TracedStone,
        solid_preview::{
            diagram2d::PanelKind,
            facet_map::FacetMap,
            preview_state::{
                FacetOwners, FrameGeometry, PickBuffer, SolidPickState, SolidPreviewState,
            },
        },
        tutorial_events::raise,
    },
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_editor::{
    guide::viewing_events as events,
    manipulate::{
        ActiveDrag, DiscardReason, FacetFrame, GestureSamples, HandleKind, HandleLayout,
        HandleTarget,
        pick_mode::{PickExit, PickSession},
        provisional::frame_updates_mast_cache,
    },
};
use slint::ComponentHandle as _;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// The solved masts of a provisional-generation frame stamped `generation`, handed over by
/// the sink (which never writes them into `solid_last_solved`). Ignored without a session,
/// and for a frame that answers an older revision of the provisional design.
pub(super) fn note_provisional_masts(generation: u64, masts: Vec<SolvedTier>) {
    slice::note_masts(generation, masts);
}

/// A replan of the COMMITTED design was just submitted: it replaced whatever provisional
/// replan was still queued (the plan gate keeps only the newest job), so the Slice tool
/// stops waiting for that frame. See `ProvisionalSlice::landed_action`.
pub(super) fn note_committed_replan_submitted(ui: &MainWindow) {
    slice::clear_awaiting(ui);
}

/// The planes of a provisional-generation frame, handed over by the sink so redraws that
/// reproject the committed planes keep showing the provisional facet. Ignored without a
/// session or for planes that do not match it.
pub(super) fn note_provisional_planes(generation: u64, planes: &[(glam::Vec3, f32)]) {
    slice::note_planes(generation, planes);
}

/// A tier-list selection change is about to replan the committed design: the
/// provisional slice (if any) cannot outlive it.
pub(super) fn drop_provisional_for_selection(ui: &MainWindow) {
    meet_pick::leave_for_selection(ui);
    slice::drop_for_selection(ui);
}

/// A preview is about to take the picture: the provisional slice would be drawn under it.
pub(super) fn drop_provisional_for_preview(ui: &MainWindow) {
    slice::drop_for_preview(ui);
}

/// Pushes the Meet Point row and the Pick Meet pill's availability for the selected tier.
pub(super) use meet_pick::publish_row as publish_meet_pick_row;

/// The shared handles every manipulation callback needs, cloned into each closure and
/// stored once in [`CTX`] for [`on_frame_landed`] (which only receives the window).
#[derive(Clone)]
struct Shared {
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
    geometry: Arc<Mutex<Option<FrameGeometry>>>,
    /// The last frame's pick buffer, which pick mode reads to see which corners are hidden.
    pick: Arc<Mutex<Option<PickBuffer>>>,
    /// The last frame's facet-id-to-tier tables.
    facet_owners: Arc<Mutex<Arc<FacetOwners>>>,
}

/// What the handles are currently drawn on: the selected tier, the facet whose
/// centroid anchors them, and their layout in the pick frame of the frame they were
/// computed from.
#[derive(Clone, Debug)]
struct Target {
    tier: usize,
    frame: FacetFrame,
    layout: HandleLayout,
    label: String,
    /// Whether `tier` is the provisional slice tier (an index one past the committed
    /// design's last tier) rather than a tier of `EditorState`.
    provisional: bool,
    /// The facet the handles anchor on (`None` at a provisional slice's tangency contact).
    facet: Option<u32>,
    /// Set when the handles sit on a Diagram panel: which panel, which handles it offers,
    /// and the index handle's rotation about the panel centre. `None` in the 3D views.
    diagram: Option<diagram::DiagramPlacement>,
}

impl Target {
    /// The shared handle target a gesture begins on.
    fn handle_target(&self) -> HandleTarget {
        HandleTarget {
            // The desktop asks the editor state for the relation (`handles::driven_relation`).
            driven_by: None,
            tier: self.tier,
            frame: self.frame,
            layout: self.layout,
            label: self.label.clone(),
            provisional: self.provisional,
            facet: self.facet,
        }
    }
}

/// The [`FacetMap`] of one (design generation, solved-masts generation) pair, kept so
/// a stream of camera frames does not rebuild it.
struct CachedFacetMap {
    design_generation: u64,
    solved_generation: u64,
    map: Rc<FacetMap>,
}

/// The UI-thread-confined state of the manipulation tools.
struct HandleSession {
    /// Where the handles are drawn now; `None` while they are hidden.
    target: Option<Target>,
    facet_map: Option<CachedFacetMap>,
    /// The handle under the pointer (no drag in progress).
    hovered: Option<HandleKind>,
    /// Whether `ManipulateModel.hint_text` currently holds OUR hover hint (so hiding
    /// the handles clears it without wiping a hint another tool wrote).
    hover_hint_active: bool,
    /// Last semantic selection-hint inputs handled while the hint line was available.
    /// This catches relation and preference edits on the same selected tier.
    selection_hint_context: Option<pleochroma_editor::manipulate::selection_hint::SelectionContext>,
    /// The gesture in progress, if any.
    drag: Option<ActiveDrag>,
    /// The gesture numbers: only the gesture that posted a queued drag sample takes it.
    samples: GestureSamples,
    /// The Slice tool's line gesture and provisional tier.
    slice: slice::SliceState,
    /// The Diagram panel the pointer last entered that offered handles; the handles sit on
    /// it while it keeps offering them (see `diagram::follow_pointer`).
    diagram_panel: Option<PanelKind>,
    /// Pick mode, the corners it offers and the Meet Point row's stamp.
    pick: PickSession,
    /// The facet ids outlined for pick mode's lit ring.
    pick_outline: Vec<u32>,
    /// The Show Surface Finish overlay's per-facet planes and finishes of the last frame
    /// numbering, so a camera frame does not work them out again.
    surface_finishes: Option<surface_overlay::FinishCache>,
    /// What the Stone tab's derived state shows; see `crystal_axis_overlay::on_frame`.
    traced_stone: Option<TracedStone>,
    /// The shown names of all tiers, with the design generation they were built for.
    tier_names: Option<(u64, Rc<Vec<String>>)>,
}

impl Default for HandleSession {
    fn default() -> Self {
        Self {
            target: None,
            facet_map: None,
            hovered: None,
            hover_hint_active: false,
            selection_hint_context: None,
            drag: None,
            samples: GestureSamples::new(),
            slice: slice::SliceState::new(),
            diagram_panel: None,
            pick: PickSession::new(),
            pick_outline: Vec::new(),
            surface_finishes: None,
            traced_stone: None,
            tier_names: None,
        }
    }
}

crate::gui::window_local::window_local! {
    /// The session, UI-thread-only like `facet_overlay`'s `FACET_OVERLAY`. Never
    /// borrowed across a call that can re-enter (a drag is taken out of it while it
    /// is being worked on and put back afterwards).
    static SESSION: HandleSession, holds: |_| false;

    /// The handles [`setup_manipulate_callbacks`] captured, for [`on_frame_landed`].
    static CTX: Option<Shared>, holds: Option::is_some;
}

/// Writes `text` into the hint line under the toolbar.
fn set_hint(ui: &MainWindow, text: &str) {
    ui.global::<ManipulateModel>().set_hint_text(text.into());
}

/// Whether the picture offers Slice and Pick Meet: the editor's own design, drawn with the Solid
/// layer. The view asks the same two properties (`ShowState.tools`).
fn view_offers_tools(ui: &MainWindow) -> bool {
    ui.global::<SolidPreviewModel>().get_solid_selected()
        && !ui.global::<ViewportModel>().get_view_only()
}

/// Writes the hint that applies while no handle is under the pointer: the armed pick's, else the
/// Slice tool's, else the selected tier's, else nothing. A lit facet handle keeps its own hint.
fn rest_the_hint_line(ui: &MainWindow, ctx: &Shared) {
    if meet_pick::is_armed() {
        meet_pick::sync_lit(ui, ctx);
        return;
    }
    if SESSION.with(|session| session.hovered.is_some()) {
        return;
    }
    slice::resting_hint(ui);
    handles::reword_selection_hint(ui, ctx);
}

/// The picture has another view or another owner: Pick Meet ends where it is not offered, and the
/// hint line says what still applies. Runs in the next turn, because the callers hold borrows.
pub(in crate::gui) fn picture_changed(ui: &MainWindow) {
    // The post fails only when the event loop is gone, and then no picture is left to follow.
    let _ = ui.as_weak().upgrade_in_event_loop(|ui| {
        if let Some(ctx) = CTX.with(Clone::clone) {
            follow_picture(&ui, &ctx);
        }
    });
}

/// [`picture_changed`]'s work, in the turn after the change.
fn follow_picture(ui: &MainWindow, ctx: &Shared) {
    let axis = ui.global::<CrystalAxisModel>();
    // A drag holds its handles and its hint, and its end places both anew.
    if ui.global::<ManipulateModel>().get_dragging() || axis.get_dragging() {
        return;
    }
    handles::refresh_handles(ui, ctx);
    meet_pick::refresh(ui, ctx);
    // A lit axis handle keeps its hint.
    if axis.get_hovered() < 0 {
        rest_the_hint_line(ui, ctx);
    }
}

/// Wires every `ManipulateModel` callback and stores the shared handles for
/// [`on_frame_landed`]. Called once from `setup_editor_tertiary_callbacks`.
pub(super) fn setup_manipulate_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    solid_pick_state: &SolidPickState,
) {
    let ctx = Shared {
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
        geometry: Arc::clone(&solid_pick_state.geometry),
        pick: Arc::clone(&solid_pick_state.pick),
        facet_owners: Arc::clone(&solid_pick_state.facet_owners),
    };
    CTX.set(Some(ctx.clone()));
    wire_pointer_callbacks(ui, &ctx);
    wire_drag_callbacks(ui, &ctx);
    wire_slice_callbacks(ui, &ctx);
    meet_pick::setup(ui, &ctx);
}

/// The Slice tool: mode toggle, the line gesture, and the provisional tier's buttons.
fn wire_slice_callbacks(ui: &MainWindow, ctx: &Shared) {
    let model = ui.global::<ManipulateModel>();
    let ui_weak = ui.as_weak();
    let toggle_ctx = ctx.clone();
    model.on_slice_toggled(move || {
        if let Some(ui) = ui_weak.upgrade() {
            // The two tools exclude each other: switching Slice on ends pick mode.
            if ui.global::<ManipulateModel>().get_slice_mode() {
                meet_pick::leave(&ui, &toggle_ctx, PickExit::Slice);
            }
            slice::toggled(&ui, &toggle_ctx);
        }
    });
    let ui_weak = ui.as_weak();
    model.on_slice_begin(move |x: f32, y: f32| {
        if let Some(ui) = ui_weak.upgrade() {
            slice::begin(&ui, x, y);
        }
    });
    let ui_weak = ui.as_weak();
    model.on_slice_move(move |x: f32, y: f32| {
        if let Some(ui) = ui_weak.upgrade() {
            slice::move_to(&ui, x, y);
        }
    });
    let ui_weak = ui.as_weak();
    let end_ctx = ctx.clone();
    model.on_slice_end(move |x: f32, y: f32| {
        if let Some(ui) = ui_weak.upgrade() {
            slice::end(&ui, &end_ctx, x, y);
        }
    });
    let ui_weak = ui.as_weak();
    model.on_slice_cancel(move || {
        if let Some(ui) = ui_weak.upgrade() {
            slice::cancel_gesture(&ui);
        }
    });
    wire_provisional_buttons(ui, ctx);
}

/// Flip, Keep, Discard and the Symmetric toggle of the provisional tier.
fn wire_provisional_buttons(ui: &MainWindow, ctx: &Shared) {
    let model = ui.global::<ManipulateModel>();
    let ui_weak = ui.as_weak();
    let flip_ctx = ctx.clone();
    model.on_slice_flip(move || {
        if let Some(ui) = ui_weak.upgrade() {
            slice::flip(&ui, &flip_ctx);
        }
    });
    let ui_weak = ui.as_weak();
    let keep_ctx = ctx.clone();
    model.on_slice_keep(move || {
        if let Some(ui) = ui_weak.upgrade() {
            slice::keep(&ui, &keep_ctx);
        }
    });
    let ui_weak = ui.as_weak();
    let discard_ctx = ctx.clone();
    model.on_slice_discard(move || {
        if let Some(ui) = ui_weak.upgrade() {
            slice::discard(&ui, &discard_ctx, DiscardReason::User);
        }
    });
    let ui_weak = ui.as_weak();
    let symmetric_ctx = ctx.clone();
    model.on_slice_symmetric_toggled(move || {
        if let Some(ui) = ui_weak.upgrade() {
            // Remembered across sessions (the Slice mode itself is not).
            crate::gui::preferences::persist_slice_symmetric(
                ui.global::<ManipulateModel>().get_slice_symmetric(),
            );
            slice::symmetric_toggled(&ui, &symmetric_ctx);
            // A tutorial step may wait for the Symmetric pill to be used.
            raise(&ui, events::SLICE_SYMMETRIC_TOGGLED);
        }
    });
}

/// Hit-testing, hover and the Snap pill (which is remembered, see
/// `gui::preferences::persist_snap_off`).
fn wire_pointer_callbacks(ui: &MainWindow, ctx: &Shared) {
    let model = ui.global::<ManipulateModel>();
    let ui_weak = ui.as_weak();
    model.on_handle_hit_test(move |x: f32, y: f32| {
        ui_weak
            .upgrade()
            .map_or(-1, |ui| handles::hit_test_int(&ui, x, y))
    });
    let ui_weak = ui.as_weak();
    let hover_ctx = ctx.clone();
    model.on_handle_hover(move |x: f32, y: f32| {
        if let Some(ui) = ui_weak.upgrade() {
            handles::hover(&ui, &hover_ctx, x, y);
        }
    });
    let ui_weak = ui.as_weak();
    let snap_ctx = ctx.clone();
    model.on_snap_toggled(move || {
        if let Some(ui) = ui_weak.upgrade() {
            // Remembered across sessions; the toolbar pill and the Preferences switch both land
            // here.
            crate::gui::preferences::persist_snap_off(
                ui.global::<ManipulateModel>().get_snap_off(),
            );
            handles::refresh_hover_hint(&ui, &snap_ctx);
            // A tutorial step may wait for the Snap pill to be clicked.
            raise(&ui, events::SNAP_TOGGLED);
        }
    });
}

/// The drag gesture: begin, move (through the 16 ms intent queue), end, cancel.
fn wire_drag_callbacks(ui: &MainWindow, ctx: &Shared) {
    let model = ui.global::<ManipulateModel>();
    let queue = {
        let ctx = ctx.clone();
        let ui_weak = ui.as_weak();
        EditIntentQueue::new(move |intent: EditIntent| {
            if let Some(ui) = ui_weak.upgrade() {
                drag::apply_intent(&ui, &ctx, &intent);
            }
        })
    };
    let ui_weak = ui.as_weak();
    let begin_ctx = ctx.clone();
    let begin_queue = Rc::clone(&queue);
    let end_queue = Rc::clone(&queue);
    let cancel_queue = Rc::clone(&queue);
    model.on_drag_begin(move |kind: i32, x: f32, y: f32| {
        if let Some(ui) = ui_weak.upgrade() {
            // A value queued by the last gesture must not reach this one.
            begin_queue.discard_pending();
            drag::begin(&ui, &begin_ctx, kind, x, y);
        }
    });
    let ui_weak = ui.as_weak();
    model.on_drag_move(move |x: f32, y: f32, shift: bool| {
        if let Some(ui) = ui_weak.upgrade() {
            drag::move_to(&ui, &queue, x, y, shift);
        }
    });
    let ui_weak = ui.as_weak();
    let end_ctx = ctx.clone();
    model.on_drag_end(move || {
        if let Some(ui) = ui_weak.upgrade() {
            // The release flushes the newest value itself; the queued one is obsolete.
            end_queue.discard_pending();
            drag::end(&ui, &end_ctx);
        }
    });
    let ui_weak = ui.as_weak();
    let cancel_ctx = ctx.clone();
    model.on_drag_cancel(move || {
        if let Some(ui) = ui_weak.upgrade() {
            cancel_queue.discard_pending();
            drag::cancel(&ui, &cancel_ctx);
        }
    });
    crystal_axis_overlay::setup(ui, ctx);
    surface_overlay::setup(ui, ctx);
}

/// The picture on screen is an older one, as `facet_selection` now records: the handles are
/// placed again, which places none on it. A drag goes on; its next frame decides.
pub(super) fn on_picture_failed(ui: &MainWindow) {
    let Some(ctx) = CTX.with(Clone::clone) else {
        return;
    };
    handles::refresh_handles(ui, &ctx);
}

/// Runs after every solid-preview frame has been stored (see
/// `gui::editor::on_solid_frame_landed`): re-places the handles on the new frame, or,
/// mid-drag, refreshes the "follows your drag" feedback.
pub(super) fn on_frame_landed(ui: &MainWindow, generation: u64, planned: bool) {
    let Some(ctx) = CTX.with(Clone::clone) else {
        return;
    };
    // A provisional slice cannot outlive an edit of the committed design, and a frame of
    // the committed design that lands over it (an idle replan, a background solve)
    // brings the provisional picture back.
    if slice::on_landed(ui, &ctx, generation, planned) {
        return;
    }
    slice::sync_outline(ui, &ctx);
    crystal_axis_overlay::on_frame(ui, &ctx);
    surface_overlay::refresh(ui, &ctx);
    if ui.global::<ManipulateModel>().get_dragging() {
        drag::update_feedback(ui, &ctx);
    } else {
        handles::refresh_handles(ui, &ctx);
    }
    // After the handles, so the pick-mode hint is the last word on the hint line.
    meet_pick::on_frame_landed(ui, &ctx, generation);
}
