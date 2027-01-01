//! The Slice tool: a line dragged across the stone becomes a PROVISIONAL facet, tweaked
//! with the same three handles, then kept (one `Edit::AddTier`) or discarded.
//!
//! The session and its rules are `pleochroma_editor::manipulate::ProvisionalSlice`, shared
//! with the web app and Android. This module is the desktop's part: where the session is
//! held, the Slint calls and the replan submission.
//!
//! # The provisional session
//!
//! [`ProvisionalSlice`] lives in the manipulation session ([`super::SESSION`]), never in
//! `EditorState`: it owns a clone of the committed design with the new tier appended at
//! `len()`, and it is rendered by submitting a replan of that clone under
//! [`ProvisionalSlice::generation`]. `gui::solid_sink` recognises the generation and keeps
//! the frame out of `solid_last_solved`, the tier table and the path tracer's planes, so
//! only the pick buffer, the hover/tier tables and the geometry (what is on screen)
//! follow it. The frame's solved masts reach the session through
//! [`note_masts`], because the sink does not cache them.
//!
//! A drag on the provisional facet edits the clone in place ([`apply_step`]) and
//! resubmits ([`resubmit`]): no history entry, no toast. While the session exists the
//! committed design must not change underneath it: [`on_landed`] compares the session's
//! `base_generation` with the editor's on every landed frame ([`expire_if_stale`] does
//! the same before a button).
//!
//! # Keeping the provisional picture on screen
//!
//! Three things could put the committed stone back over the provisional facet, and each
//! is answered here:
//!
//! - a frame of the COMMITTED design landing (the idle replan, a background solve, a
//!   selection replan): [`on_landed`] sees its generation and resubmits the provisional
//!   design ([`ProvisionalSlice::landed_action`]); a provisional frame can never cause that
//!   in turn;
//! - a redraw that reprojects the committed planes (a camera orbit, a view-mode
//!   switch, a solve landing): [`note_planes`] hands the provisional frame's planes to
//!   `SolidPreviewState::set_planes_override`, so every such redraw draws them;
//! - a replan that rebuilds the render style: the green outline is stored with
//!   `SolidPreviewState::set_outlines` and stamped on every draw.
//!
//! The other way round, what the tool's own last plan still draws must not come back after
//! Keep or Discard: [`tear_down`] calls `SolidPreviewState::retire_picture` beside
//! `set_planes_override(None)`, so a provisional frame that is still on its way is not drawn.

mod keep;
mod state;
#[cfg(test)]
mod survival_tests;

use crate::gui::messages::MessageKind;
use super::{
    CTX, SESSION, Shared, Target, frame_updates_mast_cache, handles, set_hint, view_offers_tools,
};
use crate::{
    MainWindow, ManipulateModel, SolidPreviewModel,
    gui::{
        editor::{
            callbacks::resubmit_facet_overlay,
            state::EditorState,
            view::{ReplanSource, submit_preview_replan, submit_preview_replan_chained},
        },
        show_toast,
        solid_preview::{
            cut_slider::current_steps, facet_selection::resubmit_facet_overlay_for_next_frame,
            preview_state::FrameGeometry,
        },
        tutorial_events::raise,
    },
};
use glam::Vec3;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    guide::viewing_events as events,
    manipulate::{
        AppliedEdit, DiscardReason, DrawnFrame, GestureInputs, HandleAvailability,
        ProvisionalSlice, SliceLine, SliceSide, Snapshot, Step,
        provisional::{
            CornerPoints, LandedAction, resting_hint as resting_hint_text, session_outlives,
        },
        text,
    },
};
use slint::ComponentHandle as _;
use std::{
    collections::BTreeSet,
    sync::{Arc, PoisonError},
};

pub(super) use keep::keep;
pub(super) use state::SliceState;

/// Runs `f` on the provisional session, if any. `f` must not touch the session itself.
fn with_provisional<R>(f: impl FnOnce(&mut ProvisionalSlice) -> R) -> Option<R> {
    SESSION.with_mut(|cell| cell.slice.provisional.as_mut().map(f))
}

/// [`with_provisional`] for a read-only look.
fn with_provisional_ref<R>(f: impl FnOnce(&ProvisionalSlice) -> R) -> Option<R> {
    SESSION.with(|cell| cell.slice.provisional.as_ref().map(f))
}

/// Pushes `ManipulateModel.provisional_keep_enabled` from the session's current evidence:
/// an edit of the provisional tier or a submitted replan disables the Keep control at
/// once, and only the answering frame with positive survival enables it again.
/// The same rule `keep` guards Enter and direct calls with.
fn publish_keep_control(ui: &MainWindow) {
    let ready = with_provisional_ref(ProvisionalSlice::may_keep).unwrap_or(false);
    ui.global::<ManipulateModel>()
        .set_provisional_keep_enabled(ready);
}

/// Whether a provisional slice exists.
pub(super) fn is_active() -> bool {
    SESSION.with(|cell| cell.slice.provisional.is_some())
}

/// The handles on screen on the provisional tier, or `None` without a session.
pub(super) fn shown_handles() -> Option<HandleAvailability> {
    with_provisional_ref(ProvisionalSlice::shown_handles)
}

/// The provisional hint, or `None` without a session.
pub(super) fn provisional_hint_text() -> Option<String> {
    with_provisional_ref(|p| p.hint(text::InputStyle::Pointer))
}

/// Writes the hint that belongs to no handle: the Cut slider's warning, the provisional
/// tier's, else Slice mode's, else nothing. The last two only where the picture offers the
/// Slice tool.
pub(super) fn resting_hint(ui: &MainWindow) {
    let model = ui.global::<ManipulateModel>();
    let cutoff = ui.global::<SolidPreviewModel>().get_tier_cutoff();
    let (slice_mode, symmetric) = (model.get_slice_mode(), model.get_slice_symmetric());
    let offered = view_offers_tools(ui);
    let hint = SESSION.with(|cell| {
        resting_hint_text(
            cell.slice.provisional.as_ref().filter(|_| offered),
            cutoff,
            slice_mode && offered,
            symmetric,
            text::InputStyle::Pointer,
        )
    });
    set_hint(ui, &hint);
}

/// The handle target on the provisional tier for the frame `geometry`, or `None`
/// without a session or before a frame's masts describe it.
pub(super) fn place_provisional(geometry: &FrameGeometry) -> Option<Target> {
    let drawn = handles::drawn_frame()?;
    with_provisional(|p| {
        let map = p.facet_map()?;
        let target =
            handles::target_for(geometry, drawn, &map, &p.design, p.tier_index, None, true)?;
        // The hints name the handles this placement shows.
        p.note_shown_handles(handles::drawn_handles(&target, true, None));
        Some(target)
    })
    .flatten()
}

/// What a handle press on the provisional tier starts from: the document `epoch` and the
/// dead zone in pick pixels.
pub(super) fn gesture_inputs(epoch: u64, dead_zone_px: f32) -> Option<GestureInputs> {
    with_provisional_ref(|p| p.gesture_inputs(epoch, dead_zone_px)).flatten()
}

/// The solved masts of a provisional-generation frame stamped `generation` (see
/// `gui::solid_sink`). Kept only when the frame answers the session's current revision:
/// the masts of a frame in flight when an edit landed solved the design before it.
pub(super) fn note_masts(generation: u64, masts: Vec<SolvedTier>) {
    with_provisional(|p| {
        if p.answers(generation) {
            p.note_masts(masts);
        }
    });
}

/// The outline update a landed frame brings ([`ProvisionalSlice::take_outline_update`])
/// and whether it answers a depth edit with a facet on the stone. `None` when nothing is
/// new.
fn land_outline(frame: Option<(&FrameGeometry, DrawnFrame)>) -> Option<(bool, Vec<u32>, bool)> {
    with_provisional(|p| {
        let (changed, ids) = p.take_outline_update(frame)?;
        Some((changed, ids, p.take_depth_cut()))
    })
    .flatten()
}

/// Turns a landed provisional frame's masts into the green outline (and refreshes the
/// hint's facet count). Cheap when nothing is new.
pub(super) fn sync_outline(ui: &MainWindow, ctx: &Shared) {
    let geometry = ctx
        .geometry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let outcome = land_outline(geometry.as_ref().zip(handles::drawn_frame()));
    publish_keep_control(ui);
    let Some((changed, ids, cuts_stone)) = outcome else {
        return;
    };
    if changed {
        // The ids number the stone about to be drawn, not the one on screen: unstamped.
        resubmit_facet_overlay_for_next_frame(&ctx.preview_state, move |overlay| {
            overlay.provisional = ids;
        });
    }
    if cuts_stone {
        // A tutorial step may wait for the new facet to reach the stone.
        raise(ui, events::SLICE_CUTS_STONE);
    }
    let hover_active = SESSION.with(|cell| cell.hover_hint_active);
    if !ui.global::<ManipulateModel>().get_dragging() && !hover_active {
        resting_hint(ui);
    }
}

/// Applies one throttled handle step to the provisional tier in place (no history, no
/// panel refresh). `None` when nothing changed.
pub(super) fn apply_step(step: Step) -> Option<AppliedEdit> {
    with_provisional(|p| p.apply_step(step)).flatten()
}

/// Puts the session's tier, target and picked corner back as `snapshot` holds them.
fn restore_session(snapshot: Snapshot) -> bool {
    with_provisional(|p| p.restore(snapshot)).unwrap_or(false)
}

/// Puts the provisional tier back the way a handle press found it (Escape mid-drag) and
/// re-renders.
pub(super) fn restore_tier(ui: &MainWindow, ctx: &Shared, snapshot: Snapshot) {
    if restore_session(snapshot) {
        resubmit(ui, ctx);
    }
}

/// What a provisional replan submits.
struct Replan {
    design: Arc<Design>,
    last_solved: Option<Vec<SolvedTier>>,
    dirty: BTreeSet<usize>,
    generation: u64,
}

/// The session's next replan, given the committed design's solved masts if the UI has
/// them; from now on the session awaits its frame. `None` without a session.
fn take_replan(committed: Option<&[SolvedTier]>) -> Option<Replan> {
    with_provisional(|p| {
        p.await_frame();
        let (last_solved, dirty) = p.replan_chain(committed);
        Replan {
            design: Arc::clone(&p.design),
            last_solved,
            dirty,
            generation: p.generation(),
        }
    })
}

/// Renders the provisional design: a replan stamped with the session's provisional tag,
/// so the sink and `submit_preview_replan_chained` keep it out of the committed caches.
/// It chains from the session's masts, or the committed ones before the first frame
/// ([`ProvisionalSlice::replan_chain`]), with `dirty = {provisional tier}`: a re-solve
/// that fits the preview budget on a large design.
///
/// The replan draws the stone at the Cut slider's current cut. When the slider has moved,
/// the held planes belong to the old cut and are dropped, so a redraw before the new frame
/// lands does not show them ([`note_planes`] then takes the new frame's planes).
pub(super) fn resubmit(ui: &MainWindow, ctx: &Shared) {
    // The committed design's masts, only when they were solved for the session's own base.
    let committed = with_provisional_ref(|p| (p.tier_index, p.base_generation))
        .and_then(|(tiers, generation)| handles::masts_of_generation(ctx, tiers, generation));
    let Some(Replan {
        design,
        last_solved,
        dirty,
        generation,
    }) = take_replan(committed.as_deref())
    else {
        return;
    };
    publish_keep_control(ui);
    let cut_steps = current_steps(ui, &design);
    if with_provisional(|p| p.set_cut_steps(cut_steps)) == Some(true) {
        ctx.preview_state.set_planes_override(None);
    }
    submit_preview_replan_chained(
        ui,
        &ctx.render_ctx,
        &ctx.preview_state,
        ReplanSource {
            design: &design,
            generation,
        },
        dirty,
        last_solved,
    );
}

/// Re-renders the committed design (the provisional outline goes away).
fn replan_committed(ui: &MainWindow, ctx: &Shared) {
    if let Ok(st) = ctx.state.try_borrow() {
        submit_preview_replan(
            ui,
            &ctx.render_ctx,
            &ctx.preview_state,
            &ctx.solid_last_solved,
            &st,
            BTreeSet::new(),
            false,
        );
    }
}

/// Removes the session and everything drawn for it (outline, a drag on it, the buttons).
fn tear_down(ui: &MainWindow, ctx: &Shared) -> Option<ProvisionalSlice> {
    let (session, dragging_it) = SESSION.with_mut(|session| {
        let taken = session.slice.end();
        let dragging_it = taken.is_some() && session.drag.as_ref().is_some_and(|d| d.provisional);
        if dragging_it {
            session.drag = None;
        }
        (taken, dragging_it)
    });
    let session = session?;
    let model = ui.global::<ManipulateModel>();
    model.set_provisional_active(false);
    model.set_provisional_label("".into());
    model.set_provisional_keep_enabled(false);
    if dragging_it {
        model.set_dragging(false);
        model.set_hovered_handle(-1);
    }
    resubmit_facet_overlay(&ctx.preview_state, |overlay| overlay.provisional.clear());
    // Redraws reproject the committed planes again.
    ctx.preview_state.set_planes_override(None);
    ctx.preview_state.retire_picture();
    Some(session)
}

/// The toast that says why `session` ended.
fn end_message(session: &ProvisionalSlice, reason: DiscardReason) -> String {
    reason.toast(&session.label().unwrap_or_default())
}

/// Drops the provisional slice (Discard, Escape, leaving Slice mode, an edit underneath
/// it). A no-op without a session.
pub(super) fn discard(ui: &MainWindow, ctx: &Shared, reason: DiscardReason) {
    let Some(session) = tear_down(ui, ctx) else {
        return;
    };
    if reason.replans() {
        replan_committed(ui, ctx);
    }
    handles::refresh_handles(ui, ctx);
    resting_hint(ui);
    show_toast(ui, &end_message(&session, reason), MessageKind::Info);
}

/// A tier-list selection change is about to replan the committed design: end the
/// session first (its replan is the caller's).
pub(super) fn drop_for_selection(ui: &MainWindow) {
    let Some(ctx) = CTX.with(Clone::clone) else {
        return;
    };
    discard(ui, &ctx, DiscardReason::SelectionChanged);
}

/// A preview is about to take the picture: end the session.
pub(super) fn drop_for_preview(ui: &MainWindow) {
    let Some(ctx) = CTX.with(Clone::clone) else {
        return;
    };
    discard(ui, &ctx, DiscardReason::PreviewStarted);
}

/// Discards the session when the committed design has moved on since it began. Returns
/// whether it did.
pub(super) fn expire_if_stale(ui: &MainWindow, ctx: &Shared) -> bool {
    let Some(base) = with_provisional_ref(|p| p.base_generation) else {
        return false;
    };
    let stale = ctx
        .state
        .try_borrow()
        .is_ok_and(|st| !session_outlives(base, st.current_generation()));
    if stale {
        discard(ui, ctx, DiscardReason::DesignChanged);
    }
    stale
}

/// A solid-preview frame stamped `frame_generation` has landed: keeps a live provisional
/// session on screen ([`ProvisionalSlice::landed_action`]). Returns whether the session
/// was discarded.
pub(super) fn on_landed(
    ui: &MainWindow,
    ctx: &Shared,
    frame_generation: u64,
    planned: bool,
) -> bool {
    if !is_active() {
        return false;
    }
    // A provisional frame of the CURRENT revision is the answer to the last provisional
    // replan; one of an older revision was already in flight when an edit landed and answers
    // nothing.
    if !frame_updates_mast_cache(frame_generation) {
        end_wait_for(frame_generation, planned);
        publish_keep_control(ui);
    }
    // A design that is being edited right now cannot have moved on: assume it has not.
    let current = ctx
        .state
        .try_borrow()
        .ok()
        .map(|st| st.current_generation());
    let action = with_provisional_ref(|p| {
        p.landed_action(current.unwrap_or(p.base_generation), frame_generation)
    });
    match action {
        None | Some(LandedAction::Ignore) => false,
        Some(LandedAction::Resubmit) => {
            resubmit(ui, ctx);
            false
        }
        Some(LandedAction::Discard) => {
            discard(ui, ctx, DiscardReason::DesignChanged);
            true
        }
    }
}

/// A provisional frame stamped `frame_generation` landed: ends the wait for the
/// provisional picture when it answers it ([`ProvisionalSlice::frame_arrived`]).
fn end_wait_for(frame_generation: u64, planned: bool) {
    with_provisional(|p| p.frame_arrived(frame_generation, planned));
}

/// Stops waiting for a provisional frame: a committed replan took the plan gate's slot.
pub(super) fn clear_awaiting(ui: &MainWindow) {
    with_provisional(ProvisionalSlice::stop_awaiting);
    publish_keep_control(ui);
}

/// The planes a provisional-generation frame was drawn from (see
/// `gui::solid_sink`): while the session exists, every reprojecting redraw (a camera
/// orbit, a view-mode switch, a background solve) draws THESE instead of the committed
/// `RenderContext::active_planes`, so the provisional facet stays on screen. Only planes
/// that are the provisional design at its cut are taken
/// ([`ProvisionalSlice::accepts_planes`]).
pub(super) fn note_planes(generation: u64, planes: &[(Vec3, f32)]) {
    if with_provisional_ref(|p| p.accepts_planes(generation, planes.len())) != Some(true) {
        return;
    }
    if let Some(ctx) = CTX.with(Clone::clone) {
        ctx.preview_state.set_planes_override(Some(planes.to_vec()));
    }
}

/// `ManipulateModel.slice_toggled`: `slice_mode` already holds its new value.
pub(super) fn toggled(ui: &MainWindow, ctx: &Shared) {
    if ui.global::<ManipulateModel>().get_slice_mode() {
        SESSION.with_mut(|cell| cell.hover_hint_active = false);
        // A tutorial step may wait for Slice mode to be switched on.
        raise(ui, events::SLICE_STARTED);
    } else {
        cancel_gesture(ui);
        discard(ui, ctx, DiscardReason::User);
    }
    // Slice mode shows only the provisional tier's handles; leaving it brings the
    // selected facet's own back.
    handles::refresh_handles(ui, ctx);
    resting_hint(ui);
}

/// Shows the rubber band from `start` to `end` (logical coordinates).
fn set_line(ui: &MainWindow, start: (f32, f32), end: (f32, f32)) {
    let model = ui.global::<ManipulateModel>();
    model.set_line_x0(start.0);
    model.set_line_y0(start.1);
    model.set_line_x1(end.0);
    model.set_line_y1(end.1);
    model.set_slice_line_visible(true);
}

/// `ManipulateModel.slice_begin`: the press that starts a line.
pub(super) fn begin(ui: &MainWindow, x: f32, y: f32) {
    if !ui.global::<ManipulateModel>().get_slice_mode() {
        return;
    }
    SESSION.with_mut(|cell| cell.slice.gesture = Some((x, y)));
    set_line(ui, (x, y), (x, y));
}

/// `ManipulateModel.slice_move`: the pointer moved while drawing the line.
pub(super) fn move_to(ui: &MainWindow, x: f32, y: f32) {
    if let Some(start) = SESSION.with(|cell| cell.slice.gesture) {
        set_line(ui, start, (x, y));
    }
}

/// `ManipulateModel.slice_cancel`: Escape (or a cancelled pointer) mid-line.
pub(super) fn cancel_gesture(ui: &MainWindow) {
    SESSION.with_mut(|cell| cell.slice.gesture = None);
    ui.global::<ManipulateModel>().set_slice_line_visible(false);
}

/// `ManipulateModel.slice_end`: the release that finishes the line -- the cut plane is
/// snapped and the provisional tier appears.
pub(super) fn end(ui: &MainWindow, ctx: &Shared, x: f32, y: f32) {
    let Some(start) = SESSION.with_mut(|cell| cell.slice.gesture.take()) else {
        return;
    };
    ui.global::<ManipulateModel>().set_slice_line_visible(false);
    let geometry = ctx
        .geometry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let Some(geometry) = geometry else {
        set_hint(ui, text::SLICE_NEEDS_PICTURE_HINT);
        return;
    };
    let line = SliceLine::new(
        handles::pointer_to_pick(ui, start.0, start.1),
        handles::pointer_to_pick(ui, x, y),
        &geometry,
    );
    // A second line replaces the first, against the same committed stone.
    let corners = with_provisional_ref(|p| Arc::clone(&p.base_corners))
        .unwrap_or_else(|| Arc::clone(&geometry.corner_points));
    if install(ui, ctx, line, SliceSide::Right, corners, false) {
        // A tutorial step may wait for a line to become a provisional tier.
        raise(ui, events::SLICE_DRAWN);
    }
}

/// Builds the session for `line` cutting `side` off `state`'s design and holds it in
/// place of any earlier one; with `carry_depth` the depth that one had dragged in is kept
/// (Flip). Returns the new tier's name, or `None` (nothing changed) for a line that makes
/// no tier.
fn start_session(
    state: &EditorState,
    line: SliceLine,
    side: SliceSide,
    corners: CornerPoints,
    symmetric: bool,
    carry_depth: bool,
) -> Option<String> {
    let mut session = ProvisionalSlice::build(
        line,
        side,
        corners,
        &state.design,
        state.current_generation(),
        symmetric,
    )?;
    let label = session.label()?;
    SESSION.with_mut(|held| {
        held.hover_hint_active = false;
        if carry_depth && let Some(previous) = held.slice.provisional.as_ref() {
            session.carry_depth_from(previous);
        }
        held.slice.begin(session);
    });
    Some(label)
}

/// [`start_session`] for the window: renders the new session and words the hint. A line
/// that makes no tier leaves everything as it was and says why. Returns whether the
/// session was built.
fn install(
    ui: &MainWindow,
    ctx: &Shared,
    line: SliceLine,
    side: SliceSide,
    corners: CornerPoints,
    carry_depth: bool,
) -> bool {
    let model = ui.global::<ManipulateModel>();
    let symmetric = model.get_slice_symmetric();
    let built = ctx
        .state
        .try_borrow()
        .ok()
        .and_then(|st| start_session(&st, line, side, corners, symmetric, carry_depth));
    let Some(label) = built else {
        set_hint(ui, text::SLICE_TOO_SHORT_HINT);
        return false;
    };
    // A preview gives way to the slice, whose own replan draws the picture.
    crate::gui::editor::stone_preview::end_for_slice(ui);
    // A replaced session (a second line, Flip) must not keep drawing the old planes.
    ctx.preview_state.set_planes_override(None);
    model.set_provisional_label(label.into());
    model.set_provisional_active(true);
    publish_keep_control(ui);
    resubmit(ui, ctx);
    resting_hint(ui);
    true
}

/// `ManipulateModel.slice_flip`: the same line, the other side cut away, at the depth the
/// facet had been dragged in.
pub(super) fn flip(ui: &MainWindow, ctx: &Shared) {
    if expire_if_stale(ui, ctx) {
        return;
    }
    let Some((line, side, corners)) =
        with_provisional_ref(|p| (p.line, p.side.flipped(), Arc::clone(&p.base_corners)))
    else {
        return;
    };
    if install(ui, ctx, line, side, corners, true) {
        // A tutorial step may wait for the cut to be flipped to the other side.
        raise(ui, events::SLICE_FLIPPED);
    }
}

/// `ManipulateModel.slice_symmetric_toggled`: `slice_symmetric` holds its new value.
pub(super) fn symmetric_toggled(ui: &MainWindow, ctx: &Shared) {
    if expire_if_stale(ui, ctx) {
        return;
    }
    let symmetric = ui.global::<ManipulateModel>().get_slice_symmetric();
    if with_provisional(|p| p.rebuild_indices(symmetric)) == Some(true) {
        resubmit(ui, ctx);
    }
    resting_hint(ui);
}
