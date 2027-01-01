//! One handle drag, from pointer-down to release or Escape: what the gesture captured,
//! how each throttled value reaches the design, and the live feedback (the hint line and
//! the outline on the tiers that follow). The rules of the gesture are
//! `pleochroma_editor::manipulate`'s, shared with the desktop and Android.

use super::{
    VIEWS,
    place::{fit_of, pointer_to_pick},
    queue, set_hint, slice, with_views,
};
use crate::{
    AppWindow, ManipulateModel,
    app::{
        Ctx, coalesce_now,
        push::{MessageKind, show_message},
    },
    editor::{
        edit::{Dirty, finish_edit},
        nudge::{driven_refusal, with_followers},
    },
    views::{request_refresh, state::ViewsState},
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::EditError;
use pleochroma_editor::{
    edit_intent::EditIntent,
    manipulate::{
        ActiveDrag, DesignChange, DragValue, GestureAnchor, GestureEnd, GestureInputs,
        GestureUndo, HandleKind, HandleTarget, POINTER_DEAD_ZONE_PX, cancel_gesture_edit,
        gesture::{apply_step, kind_from_int, kind_to_int, snap_mode},
        target::masts_of_generation,
        text,
    },
};
use pleochroma_solid::preview::view::facets_of_tiers;
use slint::ComponentHandle;
use std::collections::BTreeSet;

/// What an applied drag step tells the rest of the app -- the path every edit ends in
/// (`editor::edit::finish_edit`): the stale rows of the tier table, the header's design
/// summary, the debounced auto-solve and save, and the views' replan (which is also what
/// lands the live re-solve the handles follow).
pub(super) fn notify_edit(ctx: &Ctx, dirty: Dirty) {
    finish_edit(ctx, dirty);
}

/// The solved masts of the last planned frame when they were solved for exactly the design
/// of `tier_count` tiers at `generation` (a stale solve of the same tier count does not
/// count).
fn solved_masts(views: &ViewsState, tier_count: usize, generation: u64) -> Option<Vec<SolvedTier>> {
    let solved = views
        .cache
        .as_ref()
        .map(|(_, masts)| (views.cache_generation, masts.as_slice()));
    masts_of_generation(solved, tier_count, generation).map(<[_]>::to_vec)
}

/// What a press on a committed tier's handle captures. It also starts a fresh
/// coalescing run: an earlier edit of this tier inside the window must not absorb the
/// gesture, and the gesture must not leak into the next edit either.
fn committed_inputs(ctx: &Ctx, target: &HandleTarget, dead_zone_px: f32) -> Option<GestureInputs> {
    let (start_angle_deg, tier_count, anchor) = {
        let mut app = ctx.state.try_borrow_mut().ok()?;
        let epoch = app.design_epoch;
        let design = app.design.as_mut()?;
        let angle = design.session.design.tiers.get(target.tier)?.angle_deg;
        design.session.end_coalesce_run();
        let anchor = GestureAnchor::new(epoch, design.session.current_generation());
        (angle, design.session.design.tiers.len(), anchor)
    };
    let masts = VIEWS.with(|cell| solved_masts(&cell.borrow(), tier_count, anchor.generation));
    Some(GestureInputs {
        start_angle_deg,
        masts,
        anchor,
        restore: None,
        dead_zone_px,
    })
}

/// The relation (as a cutter reads it, `P1 - 2`) the angle of committed tier `tier` follows,
/// `None` for a free angle or while the app state is borrowed.
fn driven_relation(ctx: &Ctx, tier: usize) -> Option<String> {
    let app = ctx.state.try_borrow().ok()?;
    app.design.as_ref()?.session.design.relation_text(tier)
}

/// The status sentence naming the tier that drives `tier` (see [`driven_refusal`]).
fn driven_reason(ctx: &Ctx, tier: usize) -> Option<String> {
    let app = ctx.state.try_borrow().ok()?;
    driven_refusal(&app.design.as_ref()?.session.design, tier)
}

/// `ManipulateModel.drag-begin`: takes the gesture's snapshot and grants (or refuses) it.
fn begin(ctx: &Ctx, kind: i32, x: f32, y: f32) {
    if !crate::editor::settle_in_place(ctx) {
        return;
    }
    let (Some(kind), Some(ui)) = (kind_from_int(kind), ctx.ui.upgrade()) else {
        return;
    };
    // A value queued by the last gesture must not reach this one.
    queue::clear();
    let grabbed = VIEWS.with(|cell| {
        let views = cell.borrow();
        let target = views.manip.target.clone()?;
        let pointer = pointer_to_pick(&views, x, y)?;
        // Touch input arrives as pointer events in the browser, so the press uses the
        // pointer dead zone in pick pixels, through the frame's own fit.
        let dead_zone_px = fit_of(&views)?.length_to_image(POINTER_DEAD_ZONE_PX);
        Some((target, pointer, dead_zone_px))
    });
    let Some((target, pointer, dead_zone_px)) = grabbed else {
        return;
    };
    if kind == HandleKind::Index && target.frame.is_indexless() {
        return;
    }
    // A tier whose angle follows a relation takes no angle drag and draws no angle handle;
    // a press that still names it is refused with the reason, which names the driving tier.
    // The provisional Slice tier is not in the design yet.
    if kind == HandleKind::Angle
        && !target.provisional
        && let Some(relation) = driven_relation(ctx, target.tier)
    {
        set_hint(
            &ui,
            &text::angle_follows_relation_hint(&target.label, &relation),
        );
        if let Some(reason) = driven_reason(ctx, target.tier) {
            show_message(ctx, MessageKind::Info, &reason);
        }
        return;
    }
    let inputs = if target.provisional {
        let Ok(epoch) = ctx.state.try_borrow().map(|app| app.design_epoch) else {
            return;
        };
        VIEWS.with(|cell| {
            cell.borrow()
                .manip
                .provisional
                .as_ref()
                .and_then(|slice| slice.gesture_inputs(epoch, dead_zone_px))
        })
    } else {
        committed_inputs(ctx, &target, dead_zone_px)
    };
    let Some(inputs) = inputs else {
        return;
    };
    let Some(drag) = ActiveDrag::begin(kind, &target, inputs, pointer, coalesce_now()) else {
        set_hint(&ui, text::NEEDS_SOLVE_HINT);
        return;
    };
    let provisional_hint = drag
        .provisional
        .then(|| {
            VIEWS.with(|cell| {
                cell.borrow()
                    .manip
                    .provisional
                    .as_ref()
                    .map(|slice| slice.hint(text::InputStyle::Pointer))
            })
        })
        .flatten();
    let hint = drag.opening_hint(provisional_hint);
    with_views(|views| {
        let mut drag = drag;
        drag.gesture = views.manip.samples.press();
        views.manip.drag = Some(drag);
        views.manip.hover_hint_active = false;
    });
    let model = ui.global::<ManipulateModel>();
    model.set_dragging(true);
    model.set_hovered_handle(kind_to_int(kind));
    set_hint(&ui, &hint);
}

/// `ManipulateModel.drag-move`: turns the pointer into a value and posts it; the queue
/// drains at most one per frame into [`apply_intent`].
fn move_to(ctx: &Ctx, x: f32, y: f32, shift: bool) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let snap = snap_mode(shift, ui.global::<ManipulateModel>().get_snap_off());
    let posted = with_views(|views| {
        let pointer = pointer_to_pick(views, x, y)?;
        let drag = views.manip.drag.as_mut()?;
        let value = drag.request(pointer, snap);
        let (tier, gesture) = (drag.tier, drag.gesture);
        views.manip.samples.post(gesture);
        Some((tier, value))
    });
    if let Some((tier, value)) = posted {
        queue::post(ctx, EditIntent::DragTier { tier, value });
    }
}

/// The queue's drain: applies the newest value of this frame.
pub(super) fn apply_intent(ctx: &Ctx, intent: &EditIntent) {
    let EditIntent::DragTier { tier, value } = *intent else {
        return;
    };
    // Taken out of the views while it is worked on, so nothing below can hit a second
    // borrow of them.
    let Some(mut drag) = with_views(|views| views.manip.drag.take()) else {
        return;
    };
    let samples = with_views(|views| views.manip.samples);
    // A queued sample of an earlier gesture never edits this one.
    if samples.takes(drag.gesture, (drag.tier, drag.start.kind), tier, value) {
        if let Err(change) = apply_value(ctx, &mut drag, value) {
            // The design moved under the gesture: it stops here and is not put back.
            stop_gesture(ctx, &drag, change);
            return;
        }
        if let Some(ui) = ctx.ui.upgrade() {
            with_views(|views| refresh_feedback(&ui, views, &mut drag));
            request_refresh(ctx);
        }
    }
    with_views(|views| views.manip.drag = Some(drag));
}

/// What happened to the design under `drag` ([`DesignChange::Replaced`] or
/// [`DesignChange::Edited`]), `None` while it is still the gesture's. A borrowed app cannot
/// say, and nothing moved while it is.
fn design_moved(ctx: &Ctx, drag: &ActiveDrag) -> Option<DesignChange> {
    let app = ctx.state.try_borrow().ok()?;
    app.generation()
        .map_or(Some(DesignChange::Replaced), |generation| {
            drag.change(app.design_epoch, generation)
        })
}

/// Ends a gesture whose design changed underneath it: clears its feedback and says so.
fn stop_gesture(ctx: &Ctx, drag: &ActiveDrag, change: DesignChange) {
    queue::clear();
    if !drag.provisional {
        end_coalesce_run(ctx);
    }
    finish_ui(ctx, drag);
    show_message(ctx, MessageKind::Info, change.stopped_toast());
}

/// Applies `value` to the design (when it differs from the last one), then tells the app
/// and asks for the live replan of the dragged tier.
///
/// Answers with the [`DesignChange`] when the design is no longer the one the gesture
/// started on: nothing is applied then.
fn apply_value(ctx: &Ctx, drag: &mut ActiveDrag, value: DragValue) -> Result<(), DesignChange> {
    if let Some(change) = design_moved(ctx, drag) {
        return Err(change);
    }
    if drag.provisional {
        // The provisional tier lives in the Slice tool's session: same throttling and
        // apply-only-on-change rule, but no `EditorSession`, history or app notice.
        let applied = with_views(|views| {
            views.manip.provisional.as_mut().is_some_and(|slice| {
                drag.drain(value, |step| Ok(slice.apply_step(step)))
            })
        });
        if applied {
            slice::resubmit(ctx);
        }
        return Ok(());
    }
    let (tier, now) = (drag.tier, drag.gesture_now);
    let applied = {
        let Ok(mut app) = ctx.state.try_borrow_mut() else {
            return Ok(());
        };
        let Some(design) = app.design.as_mut() else {
            return Ok(());
        };
        drag.drain(value, |step| {
            apply_step(&mut design.session, tier, step, now).map_err(|error| error.to_string())
        })
    };
    if applied {
        // The tiers that follow the dragged one moved with it.
        let dirty = ctx.state.try_borrow().ok().and_then(|app| {
            app.design
                .as_ref()
                .map(|d| with_followers(&d.session.design, [tier]))
        });
        notify_edit(ctx, dirty.map_or_else(|| Dirty::one(tier), Dirty::Tiers));
    }
    Ok(())
}

/// Words the live hint ("P1 -> 41.3 deg, 3 other tiers follow") and outlines the tiers
/// whose solved mast has moved since the press.
fn refresh_feedback(ui: &AppWindow, views: &mut ViewsState, drag: &mut ActiveDrag) {
    if drag.provisional {
        if let Some(hint) = views
            .manip
            .provisional
            .as_ref()
            .map(|slice| slice.hint(text::InputStyle::Pointer))
        {
            set_hint(ui, &hint);
        }
        return;
    }
    let now = views
        .cache
        .as_ref()
        .map(|(_, masts)| masts.as_slice())
        .filter(|masts| masts.len() == drag.start_masts.len());
    let (hint, moved) = drag.live_feedback(now);
    set_hint(ui, &hint);
    if moved != drag.outlined {
        let tiers: BTreeSet<usize> = moved.iter().copied().collect();
        // The drag moves flat tiers; the masts are aligned with the design's tiers.
        views.overlay.moved = facets_of_tiers(&views.tables, drag.start_masts.len(), &tiers);
        views.overlay_dirty = true;
        drag.outlined = moved;
    }
}

/// A frame landed mid-drag: its masts show which tiers follow now.
pub(super) fn update_feedback(ui: &AppWindow, views: &mut ViewsState) {
    let Some(mut drag) = views.manip.drag.take() else {
        return;
    };
    refresh_feedback(ui, views, &mut drag);
    views.manip.drag = Some(drag);
}

/// Clears everything the drag showed: the outline, the hint, the lit handle.
fn finish_ui(ctx: &Ctx, drag: &ActiveDrag) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_views(|views| {
        views.manip.hovered = None;
        views.manip.hover_hint_active = false;
        if !drag.outlined.is_empty() {
            views.overlay.moved.clear();
        }
        // An overlay pass even when nothing was outlined: mid-drag frames left the
        // handles where the press found them, and the frame that lands now (which does
        // re-place them) may otherwise not come.
        views.overlay_dirty = true;
    });
    let model = ui.global::<ManipulateModel>();
    model.set_dragging(false);
    model.set_hovered_handle(-1);
    with_views(|views| slice::resting_hint(&ui, views));
    request_refresh(ctx);
}

/// Ends the coalescing run of the committed design's history: the gesture is its own
/// undo step and must not absorb (or be absorbed by) the next edit.
pub(super) fn end_coalesce_run(ctx: &Ctx) {
    if let Ok(mut app) = ctx.state.try_borrow_mut()
        && let Some(design) = app.design.as_mut()
    {
        design.session.end_coalesce_run();
    }
}

/// Closes a released gesture on the app's design (`ActiveDrag::finish`); `None` while the
/// app is borrowed.
fn close_gesture(ctx: &Ctx, drag: &ActiveDrag) -> Option<Result<GestureEnd, EditError>> {
    let mut app = ctx.state.try_borrow_mut().ok()?;
    let epoch = app.design_epoch;
    Some(
        app.design
            .as_mut()
            .map_or(
                Ok(GestureEnd::DesignMoved(DesignChange::Replaced)),
                |design| drag.finish(&mut design.session, epoch),
            ),
    )
}

/// `ManipulateModel.drag-end`: flushes the newest pointer value, keeps the gesture as
/// its one undo step and says what it did. A gesture that came back to its start is
/// reverted without a toast.
fn end(ctx: &Ctx) {
    let Some(mut drag) = with_views(|views| views.manip.drag.take()) else {
        return;
    };
    queue::clear();
    if let Some(value) = drag.requested {
        // A design that moved applies nothing here and is reported by `close_gesture`.
        let _reported_by_close = apply_value(ctx, &mut drag, value);
    }
    let outcome = close_gesture(ctx, &drag);
    finish_ui(ctx, &drag);
    // The end has a message of its own, which must stand alone.
    let told = matches!(outcome, Some(Ok(GestureEnd::DesignMoved(_)) | Err(_)));
    // The hint line is cleared now, so a drag released on a refused value tells why once.
    let mut reason = drag.refusal_to_tell(told);
    match outcome {
        // The page holds one message, which a second one would replace: the reason of a
        // refused value follows what was done in the same one, which stays on screen.
        Some(Ok(GestureEnd::Kept { toast })) => match reason.take() {
            Some(reason) => show_message(ctx, MessageKind::Error, &format!("{toast} {reason}")),
            None => show_message(ctx, MessageKind::Info, &toast),
        },
        // The design is back: the panel, the save and the views follow as after an undo.
        Some(Ok(GestureEnd::Reverted)) => notify_edit(ctx, Dirty::All),
        Some(Ok(GestureEnd::DesignMoved(change))) => {
            show_message(ctx, MessageKind::Info, change.stopped_toast());
        }
        Some(Err(error)) => show_message(
            ctx,
            MessageKind::Error,
            &text::drag_cancel_failed_toast(&error.to_string()),
        ),
        // A provisional drag has no history entry and no toast: the hint line and the
        // Keep button are its feedback.
        Some(Ok(GestureEnd::Unchanged)) | None => {}
    }
    if let Some(reason) = reason {
        show_message(ctx, MessageKind::Error, reason);
    }
}

/// `ManipulateModel.drag-cancel`: undoes the gesture's one step, if it applied any.
fn cancel(ctx: &Ctx) {
    let Some(drag) = with_views(|views| views.manip.drag.take()) else {
        return;
    };
    queue::clear();
    if drag.provisional {
        if let Some(snapshot) = drag.restore.clone() {
            slice::restore_tier(ctx, snapshot);
        }
    } else {
        undo_gesture(ctx, drag.anchor, drag.progress.applied_generation);
    }
    finish_ui(ctx, &drag);
}

/// Undoes a cancelled gesture's step (the shared `cancel_gesture_edit`, given the design
/// the gesture started on and the session generation after its last applied edit), redraws
/// everything from a replan when it did (the same refresh the Undo button runs) and says
/// what happened. Both drags share this: their own anchor and generation are all each
/// passes.
pub(super) fn undo_gesture(ctx: &Ctx, anchor: GestureAnchor, applied_generation: Option<u64>) {
    let outcome = {
        let Ok(mut app) = ctx.state.try_borrow_mut() else {
            return;
        };
        let epoch = app.design_epoch;
        let Some(design) = app.design.as_mut() else {
            return;
        };
        cancel_gesture_edit(&mut design.session, anchor, applied_generation, epoch)
    };
    if outcome == GestureUndo::Restored {
        notify_edit(ctx, Dirty::All);
    }
    if let Some(toast) = outcome.toast() {
        let kind = if matches!(outcome, GestureUndo::Failed(_)) {
            MessageKind::Error
        } else {
            MessageKind::Info
        };
        show_message(ctx, kind, &toast);
    }
}

/// Wires the drag callbacks: begin, move (through the 16 ms intent queue), end, cancel.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<ManipulateModel>();
    let c = ctx.clone();
    model.on_drag_begin(move |kind, x, y| begin(&c, kind, x, y));
    let c = ctx.clone();
    model.on_drag_move(move |x, y, shift| move_to(&c, x, y, shift));
    let c = ctx.clone();
    model.on_drag_end(move || end(&c));
    let c = ctx.clone();
    model.on_drag_cancel(move || cancel(&c));
}
