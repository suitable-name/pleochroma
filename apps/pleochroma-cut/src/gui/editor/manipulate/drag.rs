//! One handle drag, from pointer-down to release or Escape.
//!
//! The rules of the gesture are `pleochroma_editor::manipulate`'s, shared with the web app and
//! Android; this module is the desktop wiring around them: what the press reads from the
//! window, how an applied value reaches the panel and the replan, and the toasts.

use crate::gui::messages::MessageKind;
use super::{SESSION, Shared, Target, handles, set_hint, slice};
use crate::{
    MainWindow, ManipulateModel,
    gui::{
        editor::{
            callbacks::{pick_scale, resubmit_facet_overlay, settle_in_place},
            edit_intent::{EditIntent, EditIntentQueue},
            relation_ui::with_followers,
            state::{EditorState, coalesce_timestamp},
            view::{refresh_editor_panel_stale, submit_preview_replan},
        },
        show_toast,
        solid_preview::facet_selection::resubmit_facet_overlay_from_map,
    },
};
use pleochroma_editor::manipulate::{
    ActiveDrag, DesignChange, DragValue, GestureAnchor, GestureEnd, GestureInputs, GestureUndo,
    HandleKind, cancel_gesture_edit,
    drag::POINTER_DEAD_ZONE_PX,
    gesture::{apply_step, kind_from_int, kind_to_int, snap_mode},
    text,
};
use pleochroma_solid::preview::numbering_of_map;
use slint::ComponentHandle as _;
use std::{collections::BTreeSet, sync::atomic::Ordering};

/// The number of design replacements `st` has seen: what tells one document from the next.
pub(super) fn epoch_of(st: &EditorState) -> u64 {
    st.design_epoch.load(Ordering::Relaxed)
}

/// What the gesture on `target` starts from.
///
/// A committed tier also starts a fresh coalescing run: an earlier edit of this tier inside the
/// window must not absorb the gesture, and the gesture must not leak into the next edit either.
/// A provisional tier has no history at all.
fn gesture_inputs(ctx: &Shared, target: &Target, dead_zone_px: f32) -> Option<GestureInputs> {
    if target.provisional {
        let epoch = {
            let st = ctx.state.try_borrow().ok()?;
            epoch_of(&st)
        };
        return slice::gesture_inputs(epoch, dead_zone_px);
    }
    let mut st = ctx.state.try_borrow_mut().ok()?;
    let start_angle_deg = st.design.tiers.get(target.tier)?.angle_deg;
    let anchor = GestureAnchor::new(epoch_of(&st), st.current_generation());
    let masts = handles::masts_of_generation(ctx, st.design.tiers.len(), anchor.generation);
    st.end_coalesce_run();
    Some(GestureInputs {
        start_angle_deg,
        masts,
        anchor,
        restore: None,
        dead_zone_px,
    })
}

/// `ManipulateModel.drag_begin`: takes the gesture's snapshot and grants (or refuses) it.
pub(super) fn begin(ui: &MainWindow, ctx: &Shared, kind: i32, x: f32, y: f32) {
    let Some(kind) = kind_from_int(kind) else {
        return;
    };
    // A press means the handle that is drawn: when the settle step changed the design, the
    // handles are drawn again for it and the next press takes them.
    if !settle_in_place(ui, &ctx.state) {
        return;
    }
    let Some(target) = SESSION.with(|cell| cell.target.clone()) else {
        return;
    };
    if kind == HandleKind::Index && target.frame.is_indexless() {
        return;
    }
    // A tier whose angle follows a relation has no angle handle (it is not drawn and not
    // hit-testable); a press that still names it is refused with the reason.
    if kind == HandleKind::Angle
        && let Some(relation) = handles::driven_relation(ctx, target.tier)
    {
        set_hint(
            ui,
            &text::angle_follows_relation_hint(&target.label, &relation),
        );
        return;
    }
    let dead_zone_px = POINTER_DEAD_ZONE_PX * pick_scale(ui);
    let Some(inputs) = gesture_inputs(ctx, &target, dead_zone_px) else {
        return;
    };
    let pointer = handles::pointer_to_pick(ui, x, y);
    // On a crown or pavilion panel the index handle turns the wheel about the panel centre.
    let rotation = target.diagram.and_then(|placed| placed.rotation);
    let Some(drag) = ActiveDrag::begin(
        kind,
        &target.handle_target(),
        inputs,
        pointer,
        coalesce_timestamp(),
    ) else {
        set_hint(ui, text::NEEDS_SOLVE_HINT);
        return;
    };
    let mut drag = drag.turning_about(rotation);
    drag.gesture = SESSION.with_mut(|cell| cell.samples.press());
    let hint = drag.opening_hint(slice::provisional_hint_text());
    SESSION.with_mut(|session| {
        session.drag = Some(drag);
        session.hover_hint_active = false;
    });
    let model = ui.global::<ManipulateModel>();
    model.set_dragging(true);
    model.set_hovered_handle(kind_to_int(kind));
    set_hint(ui, &hint);
}

/// `ManipulateModel.drag_move`: turns the pointer into a value and posts it; the queue
/// drains at most one per frame into [`apply_intent`].
pub(super) fn move_to(ui: &MainWindow, queue: &EditIntentQueue, x: f32, y: f32, shift: bool) {
    let snap = snap_mode(shift, ui.global::<ManipulateModel>().get_snap_off());
    let pointer = handles::pointer_to_pick(ui, x, y);
    let posted = SESSION.with_mut(|session| {
        let drag = session.drag.as_mut()?;
        let value = drag.request(pointer, snap);
        let (tier, gesture) = (drag.tier, drag.gesture);
        session.samples.post(gesture);
        Some((tier, value))
    });
    if let Some((tier, value)) = posted {
        queue.post(EditIntent::DragTier { tier, value });
    }
}

/// The queue's drain: applies the newest value of this frame.
pub(super) fn apply_intent(ui: &MainWindow, ctx: &Shared, intent: &EditIntent) {
    let EditIntent::DragTier { tier, value } = *intent else {
        return;
    };
    // Taken out of the session while it is worked on, so nothing below can hit a
    // second borrow of it.
    let Some(mut drag) = SESSION.with_mut(|cell| cell.drag.take()) else {
        return;
    };
    let samples = SESSION.with(|cell| cell.samples);
    // A queued sample of an earlier gesture never edits this one.
    if samples.takes(drag.gesture, (drag.tier, drag.start.kind), tier, value) {
        if let Err(change) = apply_value(ui, ctx, &mut drag, value) {
            // The design moved under the gesture: it stops here and is not put back.
            stop_gesture(ui, ctx, &drag, change);
            return;
        }
        refresh_feedback(ui, ctx, &mut drag);
    }
    SESSION.with_mut(|cell| cell.drag = Some(drag));
}

/// Ends a gesture whose design changed underneath it: clears its feedback and says so.
fn stop_gesture(ui: &MainWindow, ctx: &Shared, drag: &ActiveDrag, change: DesignChange) {
    if !drag.provisional
        && let Ok(mut st) = ctx.state.try_borrow_mut()
    {
        st.end_coalesce_run();
    }
    finish_ui(ui, ctx, drag);
    show_toast(ui, change.stopped_toast(), MessageKind::Info);
}

/// Applies `value` to the design (when it differs from the last one), then refreshes the
/// panel and submits the live replan for the dragged tier.
///
/// Answers with the [`DesignChange`] when the design is no longer the one the gesture
/// started on ([`DesignChange::Replaced`] or [`DesignChange::Edited`]): nothing is applied
/// then.
fn apply_value(
    ui: &MainWindow,
    ctx: &Shared,
    drag: &mut ActiveDrag,
    value: DragValue,
) -> Result<(), DesignChange> {
    if drag.provisional {
        let moved = ctx
            .state
            .try_borrow()
            .ok()
            .and_then(|st| drag.change(epoch_of(&st), st.current_generation()));
        if let Some(change) = moved {
            return Err(change);
        }
        // The provisional tier lives in `slice`'s session: same throttling and
        // apply-only-on-change rule, but no `EditorState`, history or panel refresh.
        if drag.drain(value, |step| Ok(slice::apply_step(step))) {
            slice::resubmit(ui, ctx);
        }
        return Ok(());
    }
    let Ok(mut st) = ctx.state.try_borrow_mut() else {
        return Ok(());
    };
    if let Some(change) = drag.change(epoch_of(&st), st.current_generation()) {
        return Err(change);
    }
    let (tier, now) = (drag.tier, drag.gesture_now);
    // A follower that would leave 0-90 degrees refuses the drag in words, which the hint line
    // shows until the pointer is back.
    let applied = drag.drain(value, |step| {
        apply_step(&mut st, tier, step, now).map_err(|error| error.to_string())
    });
    if applied {
        // The tiers that follow the dragged tier through a relation moved with it.
        let dirty = with_followers(&st.design, [tier]);
        refresh_editor_panel_stale(ui, &ctx.render_ctx, &st, &dirty);
        submit_preview_replan(
            ui,
            &ctx.render_ctx,
            &ctx.preview_state,
            &ctx.solid_last_solved,
            &st,
            dirty,
            false,
        );
    }
    Ok(())
}

/// Redraws everything from a full solve after the gesture's step was undone, the same
/// refresh the Undo button runs.
fn redraw_restored(ui: &MainWindow, ctx: &Shared) {
    let Ok(st) = ctx.state.try_borrow() else {
        return;
    };
    refresh_editor_panel_stale(
        ui,
        &ctx.render_ctx,
        &st,
        &(0..st.design.tiers.len()).collect(),
    );
    submit_preview_replan(
        ui,
        &ctx.render_ctx,
        &ctx.preview_state,
        &ctx.solid_last_solved,
        &st,
        BTreeSet::new(),
        true,
    );
}

/// Every facet id of the given tiers, in tier order, with the numbering of the facet map the
/// ids were computed from (`None` when there is no map, and so no ids).
fn facets_of_tiers(ctx: &Shared, tiers: &[usize]) -> (Vec<u32>, Option<u64>) {
    let Ok(st) = ctx.state.try_borrow() else {
        return (Vec::new(), None);
    };
    let Some(map) = handles::facet_map_for(ctx, st.current_generation(), &st.design) else {
        return (Vec::new(), None);
    };
    let ids = tiers
        .iter()
        .flat_map(|&tier| map.facets_of_tier(tier).iter().copied())
        .collect();
    (ids, Some(numbering_of_map(&map)))
}

/// Words the live hint ("P1 -> 41.3 deg, 3 other tiers follow") and outlines the tiers
/// whose solved mast has moved since the press.
fn refresh_feedback(ui: &MainWindow, ctx: &Shared, drag: &mut ActiveDrag) {
    if drag.provisional {
        if let Some(hint) = slice::provisional_hint_text() {
            set_hint(ui, &hint);
        }
        return;
    }
    let now = handles::aligned_masts(ctx, drag.start_masts.len());
    let (hint, moved) = drag.live_feedback(now.as_deref());
    set_hint(ui, &hint);
    if moved != drag.outlined {
        let (ids, numbering) = facets_of_tiers(ctx, &moved);
        drag.outlined = moved;
        // Stamped with the numbering of the map the ids came from: the worker draws the
        // outline only on a stone numbered the same way.
        match numbering {
            Some(numbering) => {
                resubmit_facet_overlay_from_map(&ctx.preview_state, numbering, |overlay| {
                    overlay.moved = ids;
                });
            }
            None => resubmit_facet_overlay(&ctx.preview_state, |overlay| overlay.moved = ids),
        }
    }
}

/// A solid-preview frame landed mid-drag: its masts show which tiers follow now.
pub(super) fn update_feedback(ui: &MainWindow, ctx: &Shared) {
    let Some(mut drag) = SESSION.with_mut(|cell| cell.drag.take()) else {
        return;
    };
    refresh_feedback(ui, ctx, &mut drag);
    SESSION.with_mut(|cell| cell.drag = Some(drag));
}

/// Clears everything the drag showed (the outline, the hint, the lit handle) and puts the
/// handles on the facet as it is now.
fn finish_ui(ui: &MainWindow, ctx: &Shared, drag: &ActiveDrag) {
    if !drag.outlined.is_empty() {
        resubmit_facet_overlay(&ctx.preview_state, |overlay| overlay.moved.clear());
    }
    let model = ui.global::<ManipulateModel>();
    model.set_dragging(false);
    model.set_hovered_handle(-1);
    SESSION.with_mut(|session| {
        session.hovered = None;
        session.hover_hint_active = false;
    });
    slice::resting_hint(ui);
    // While the drag ran, landed frames left the handles where the press found them, and the
    // newest frame may be on screen already: no later one has to come.
    handles::refresh_handles(ui, ctx);
}

/// `ManipulateModel.drag_end`: flushes the newest pointer value, keeps the gesture as
/// its one undo step and says what it did. A gesture that came back to its start is
/// reverted without a toast.
pub(super) fn end(ui: &MainWindow, ctx: &Shared) {
    let Some(mut drag) = SESSION.with_mut(|cell| cell.drag.take()) else {
        return;
    };
    if let Some(value) = drag.requested {
        // A design that moved applies nothing here and is reported by `finish`.
        let _reported_by_finish = apply_value(ui, ctx, &mut drag, value);
    }
    let outcome = ctx.state.try_borrow_mut().ok().map(|mut st| {
        let epoch = epoch_of(&st);
        drag.finish(&mut *st, epoch)
    });
    finish_ui(ui, ctx, &drag);
    // The end has a message of its own, which must stand alone.
    let told = matches!(outcome, Some(Ok(GestureEnd::DesignMoved(_)) | Err(_)));
    // The hint line is cleared now, so a drag released on a refused value tells why once. The
    // reason goes first: it stays on screen, while the next message takes a passing one off.
    if let Some(reason) = drag.refusal_to_tell(told) {
        show_toast(ui, reason, MessageKind::Error);
    }
    match outcome {
        Some(Ok(GestureEnd::Kept { toast })) => show_toast(ui, &toast, MessageKind::Info),
        Some(Ok(GestureEnd::Reverted)) => redraw_restored(ui, ctx),
        Some(Ok(GestureEnd::DesignMoved(change))) => {
            show_toast(ui, change.stopped_toast(), MessageKind::Info);
        }
        Some(Err(error)) => {
            let toast = text::drag_cancel_failed_toast(&error.to_string());
            show_toast(ui, &toast, MessageKind::Error);
        }
        // A provisional drag has no history entry and no toast: the hint line and the
        // Keep button are its feedback.
        Some(Ok(GestureEnd::Unchanged)) | None => {}
    }
}

/// `ManipulateModel.drag_cancel`: undoes the gesture's one step, if it applied any.
pub(super) fn cancel(ui: &MainWindow, ctx: &Shared) {
    let Some(drag) = SESSION.with_mut(|cell| cell.drag.take()) else {
        return;
    };
    if drag.provisional {
        if let Some(tier) = drag.restore.clone() {
            slice::restore_tier(ui, ctx, tier);
        }
    } else {
        let outcome = ctx.state.try_borrow_mut().ok().map(|mut st| {
            let epoch = epoch_of(&st);
            cancel_gesture_edit(
                &mut *st,
                drag.anchor,
                drag.progress.applied_generation,
                epoch,
            )
        });
        if let Some(outcome) = outcome {
            if outcome == GestureUndo::Restored {
                redraw_restored(ui, ctx);
            }
            if let Some(toast) = outcome.toast() {
                let kind = if matches!(outcome, GestureUndo::Failed(_)) {
                    MessageKind::Error
                } else {
                    MessageKind::Info
                };
                show_toast(ui, &toast, kind);
            }
        }
    }
    finish_ui(ui, ctx, &drag);
}
