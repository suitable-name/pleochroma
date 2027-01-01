//! The stone menu: what the cutter can do with one stone of the selected result.
//!
//! - **Box poses**: turn the stone to another of its four box poses (a half turn about one of
//!   its own axes). The piece and the weight stay; only the crystal axis angle changes.
//! - **Re-Fit This Piece**: fit the best stone of the design into the same piece again, under the
//!   rule (`pleochroma_cut_core::rough_plan::job::refit`), without moving the saw cuts.
//! - **Free Orientation** (a single-stone exact fit only): turn the stone by dragging it in the
//!   3D view; the planner sizes the largest stone that fits the new position at once
//!   (`rescale_pose`).
//! - **Lock / Unlock**: a locked stone is kept, and the next plan cuts the rest of the rough
//!   around it (`rough_with_locked_pieces`, listed first with `LOCKED_FIRST_NOTE`).
//! - **Reason**: why the stone is set up differently, saved with the plan and printed on the
//!   cutting sheet.
//!
//! Every action is one undo step of the planner's history (`ModelHistory::edit_stones`). A pose, a
//! lock and a Reason are choices for the stone (`StoneChoice`); a re-fit and a turn by hand
//! change the layout itself, kept as a changed layout beside the planned ones (`LayoutEdits`),
//! so undo brings the planned stone back.

mod jobs;

#[cfg(test)]
use self::jobs::{
    Landed, Refitted, StoneJob, finish_refit, land_free, land_refit, refit_on_worker,
};
use self::jobs::{start_refit, toggle_free};
use super::layouts;
use crate::{
    RoughPlanModel,
    gui::{
        rough_plan::{
            editing,
            format::effective_id,
            host::{Host, on_idle_host},
            run::{
                Asked, ListKind, PoseSnapshot, RowsBasis, ShownLayouts, ShownPlan,
                fit_in_original_frame, show_layouts,
            },
            session::Session,
            settle::settle_or_answer,
            view,
        },
        tutorial_events::raise_weak,
    },
};
use glam::DVec3;
use pleochroma_cut_core::rough_plan::{
    PlacedStone, RoughLayout, fit::StonePose, orientation::StoneChoice, rescale_pose,
};
use pleochroma_editor::{
    guide::viewing_events::{ROUGH_STONE_LOCKED, ROUGH_STONE_REASON_GIVEN},
    rough_planner::axis::{
        landing,
        notes::StoneKey,
        stone::{
            ACTION_FREE, ACTION_LOCK, ACTION_POSE, ACTION_REASON, ACTION_REFIT, turned_axes,
            with_lock_flipped, with_pose, with_reason,
        },
    },
};
use slint::{ComponentHandle, Model};
use std::rc::Rc;

/// Result `result` as the history holds it: the changed layout, else the planned one. The shown
/// layout differs from it only while a stone is being turned by hand.
fn committed_layout(session: &Session, result: usize) -> Option<&RoughLayout> {
    u32::try_from(result)
        .ok()
        .and_then(|key| session.history.edits.get(&key))
        .or_else(|| session.run.shown.base.get(result))
        .or_else(|| session.run.shown.layouts.get(result))
}

/// Whether the stone being turned by hand is still turned: the same list, its layout selected, the
/// stone not locked. The design row, the count of edits and the undo history do not matter.
fn turn_goes_on(session: &Session, selected_result: i32) -> bool {
    session.axis.free.as_ref().is_some_and(|free| {
        landing::turn_goes_on(
            free.results == session.run.revision.identity(),
            selected_result,
            free.key,
            &session.history.overrides,
        )
    })
}

/// The stones of the selected result that are locked, for the next plan to keep.
pub(in crate::gui::rough_plan) fn locked_for_plan(host: &Host) -> Result<Vec<PlacedStone>, String> {
    let selected = host.window.global::<RoughPlanModel>().get_selected_result();
    let Ok(result) = usize::try_from(selected) else {
        return Ok(Vec::new());
    };
    let session = host.session.borrow();
    let (Some(layout), Ok(result)) = (committed_layout(&session, result), u32::try_from(result))
    else {
        return Ok(Vec::new());
    };
    let mut locked = layouts::locked_stones(layout, result, &session.history.overrides);
    for stone in &mut locked {
        let status = session.run.shown.statuses.get(&stone.entry_id);
        let id = effective_id(&session.run.shown.statuses, stone.entry_id)
            .filter(|_| status != Some(&crate::gui::rough_plan::run::DesignStatus::Changed))
            .ok_or(
                "A locked design is missing or changed. Unlock that stone before re-planning.",
            )?;
        stone.entry_id = id;
    }
    Ok(locked)
}

/// Whether result `selected` of the window (-1: none) has a locked stone, which the next plan keeps.
fn result_keeps_stones(session: &Session, selected: i32) -> bool {
    let (Ok(result), Ok(key)) = (usize::try_from(selected), u32::try_from(selected)) else {
        return false;
    };
    committed_layout(session, result).is_some_and(|layout| {
        !layouts::locked_stones(layout, key, &session.history.overrides).is_empty()
    })
}

/// Whether the next plan keeps stones: the selected result has a locked one.
pub(in crate::gui::rough_plan) fn keeps_stones(host: &Host) -> bool {
    let selected = host.window.global::<RoughPlanModel>().get_selected_result();
    result_keeps_stones(&host.session.borrow(), selected)
}

/// The Reasons the cutter gave the stones [`locked_for_plan`] returns, in the same order, so the
/// plan's new results can give them back to those stones.
pub(in crate::gui::rough_plan) fn locked_reasons_for_plan(host: &Host) -> Vec<String> {
    let selected = host.window.global::<RoughPlanModel>().get_selected_result();
    let Ok(result) = usize::try_from(selected) else {
        return Vec::new();
    };
    let session = host.session.borrow();
    match (
        committed_layout(&session, result),
        u32::try_from(result).ok(),
    ) {
        (Some(layout), Some(result)) => {
            layouts::locked_reasons(layout, result, &session.history.overrides)
        }
        _ => Vec::new(),
    }
}

/// Registers the stone menu's callback.
pub(super) fn setup(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_stone_action(|stone, action, text| {
        on_idle_host(|host| stone_action(host, stone, action, &text));
    });
    model.on_stone_reason_edited(|stone, text| {
        on_idle_host(|host| type_reason(host, stone, &text));
    });
}

/// The cutter typed into the Reason of `stone`: the text is kept until it is applied, and the
/// stone's row shows it. Without the echo, a Reason that is applied and undone in one pass
/// would leave the row as it was, and the field would not notice.
fn type_reason(host: &Rc<Host>, stone: i32, text: &str) {
    let Some(key) = selected_stone(host, stone) else {
        return;
    };
    host.session
        .borrow_mut()
        .texts
        .reasons
        .type_into(key, text);
    let rows = &host.stone_rows;
    for index in 0..rows.row_count() {
        if let Some(mut row) = rows.row_data(index).filter(|row| row.stone == stone) {
            row.reason = text.into();
            rows.set_row_data(index, row);
        }
    }
}

/// Whether the shown results have the stone `key`.
fn stone_exists(session: &Session, key: StoneKey) -> bool {
    session
        .run
        .shown
        .layouts
        .get(key.result as usize)
        .is_some_and(|layout| layout.stones.len() > key.stone as usize)
}

/// Gives stone `key` the Reason `text` as one undo step and drops the draft of it.
fn give_reason(host: &Rc<Host>, key: StoneKey, text: &str) {
    host.session.borrow_mut().texts.reasons.remove(key);
    let done = edit_choice(host, key, |choice| Some(with_reason(choice, text)));
    raise_guide_event(host, done, guide_event(ACTION_REASON, text, false));
}

/// Gives every stone the Reason that is being typed for it; a Reason is never refused. The
/// draft of a stone that is gone is dropped.
pub(super) fn settle_reasons(host: &Rc<Host>) {
    let drafts = host.session.borrow_mut().texts.reasons.take();
    if drafts.is_empty() {
        return;
    }
    // A Reason given during a drag acts on the stone as it is shown.
    finish_turn(host);
    for (key, text) in drafts {
        let exists = stone_exists(&host.session.borrow(), key);
        if exists {
            give_reason(host, key, &text);
        }
    }
}

/// The stone `stone` of the selected result, as the key its choices and notes are kept by: the one
/// place that turns the window's numbers into a key.
fn selected_stone(host: &Host, stone: i32) -> Option<StoneKey> {
    let result =
        u32::try_from(host.window.global::<RoughPlanModel>().get_selected_result()).ok()?;
    let stone = u32::try_from(stone).ok()?;
    let session = host.session.borrow();
    let layout = session.run.shown.layouts.get(result as usize)?;
    (layout.stones.len() > stone as usize).then_some(StoneKey { result, stone })
}

/// An action of the stone menu.
fn stone_action(host: &Rc<Host>, stone: i32, action: i32, text: &str) {
    if action != ACTION_REASON && !settle_or_answer(host) {
        return;
    }
    let Some(key) = selected_stone(host, stone) else {
        return;
    };
    // While a stone is worked on only its Reason can change; the row says why.
    if action != ACTION_REASON && host.session.borrow().axis.stone_notes.is_working(key) {
        return;
    }
    // An action during a drag acts on the stone as it is shown.
    finish_turn(host);
    match action {
        ACTION_POSE => {
            let planned = planned_pose(&host.session.borrow(), key);
            edit_choice(host, key, |choice| with_pose(choice, text, planned.as_ref()));
        }
        ACTION_LOCK => {
            let mut locked = false;
            let done = edit_choice(host, key, |choice| {
                let next = with_lock_flipped(choice);
                locked = next.locked;
                Some(next)
            });
            raise_guide_event(host, done, guide_event(action, text, locked));
        }
        ACTION_REASON => give_reason(host, key, text),
        ACTION_REFIT => start_refit(host, key),
        ACTION_FREE => toggle_free(host, key),
        _ => {}
    }
}

/// The planner's own pose of the stone `key` when the color wizard turned it, so that Pose 1 can
/// keep it against that choice; `None` for a stone the wizard left as planned.
fn planned_pose(session: &Session, key: StoneKey) -> Option<StonePose> {
    let turned = session
        .run
        .shown
        .color
        .poses()
        .get(&(key.result, key.stone))
        .is_some_and(|&pose| pose != 0);
    if !turned {
        return None;
    }
    let layout = session.run.shown.layouts.get(key.result as usize)?;
    layout.stones.get(key.stone as usize).map(|stone| stone.pose)
}

/// The guide event a stone action raises once it changed the stone, if any. A box pose is not an
/// event the guides watch, and a Reason only counts when one was given.
fn guide_event(action: i32, text: &str, locked: bool) -> Option<&'static str> {
    match action {
        ACTION_LOCK if locked => Some(ROUGH_STONE_LOCKED),
        ACTION_REASON if !text.trim().is_empty() => Some(ROUGH_STONE_REASON_GIVEN),
        _ => None,
    }
}

/// Raises `event` when the action `done` changed the stone and `event` is one the guides watch.
fn raise_guide_event(host: &Host, done: bool, event: Option<&'static str>) {
    if done && let Some(event) = event {
        raise_weak(&host.main, event);
    }
}

/// Changes the choice for a stone through `change` (it gives `None` to refuse) as one undo step,
/// and mirrors it into the rows and the 3D view. `false` when nothing was changed.
fn edit_choice(
    host: &Rc<Host>,
    key: StoneKey,
    change: impl FnOnce(&StoneChoice) -> Option<StoneChoice>,
) -> bool {
    {
        let mut session = host.session.borrow_mut();
        let current = session
            .history
            .overrides
            .stone_choice(key.result, key.stone)
            .cloned()
            .unwrap_or_default();
        let Some(next) = change(&current) else {
            return false;
        };
        let ok = session
            .history
            .edit_overrides(|overrides| overrides.set_stone_choice(key.result, key.stone, next));
        session.after_history();
        if !ok {
            return false;
        }
    }
    editing::push_history_flags(host);
    super::sync(host);
    view::redraw_changed(host);
    true
}

/// Whether a stone is being turned by hand in the shown result.
#[must_use]
pub(in crate::gui::rough_plan) fn is_turning(host: &Host) -> bool {
    host.session.borrow().axis.free.is_some()
}

/// A drag of `(dx, dy)` pixels turns the stone being turned by hand, seen from a camera with the
/// directions `right` and `up`. Returns the result whose stone changed, for the view to draw
/// again; `None` when nothing turned (no stone is being turned, or nothing fits the new position).
pub(in crate::gui::rough_plan) fn turn(
    host: &Host,
    right: DVec3,
    up: DVec3,
    dx: f32,
    dy: f32,
) -> Option<usize> {
    let mut guard = host.session.borrow_mut();
    let session = &mut *guard;
    let free = session.axis.free.as_ref()?;
    let result = free.key.result as usize;
    let layout = session.run.shown.layouts.get_mut(result)?;
    let stone = layout.stones.get(free.key.stone as usize)?;
    let axes = turned_axes(stone.pose.axes, right, up, dx, dy);
    let entry_id = stone.entry_id;
    let kit = &free.kit;
    let fit = fit_in_original_frame(
        rescale_pose(
            &kit.region,
            &kit.hull,
            axes,
            &kit.settings,
            kit.ctx
                .as_ref()
                .and_then(pleochroma_cut_core::rough_plan::shaped::ShapedCtx::fit_mesh),
        )?,
        kit.offset_mm,
    );
    let changed =
        layouts::rebuilt_exact_fit(&fit, &kit.hull, entry_id, kit.model_volume_mm3, &kit.tail);
    if *layout == changed {
        return None;
    }
    *layout = changed;
    session.result_content_edited();
    Some(result)
}

/// The drag ended, or an action needs the stone as it is shown: the stone as it sits now is one
/// undo step (a changed layout, and the pose as the choice for the stone so the row says
/// "overridden"). Nothing is written when no stone is being turned, or when it sits as the
/// history holds it (a press without a turn).
pub(in crate::gui::rough_plan) fn finish_turn(host: &Rc<Host>) {
    {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let Some(key) = session.axis.free.as_ref().map(|free| free.key) else {
            return;
        };
        let result = key.result as usize;
        let (Some(committed), Some(shown)) = (
            committed_layout(session, result),
            session.run.shown.layouts.get(result),
        ) else {
            return;
        };
        let (committed, shown) = (committed.clone(), shown.clone());
        if !landing::commit_turn(&mut session.history, &committed, &shown, key) {
            return;
        }
        session.after_history();
    }
    editing::push_history_flags(host);
    super::sync(host);
}

/// Shows the layouts the cutter changed in place of the shown ones when they differ (after an
/// edit, an undo or a redo): the rows are formatted again, the list stays the same.
pub(super) fn refresh_layouts(host: &Rc<Host>) {
    let wizard = host.session.borrow().run.shown.color.poses().clone();
    let needed = {
        let session = host.session.borrow();
        rows_need_refresh(&session, &wizard)
    };
    if !needed {
        return;
    }
    let state = {
        let session = host.session.borrow();
        let plan = ShownPlan {
            layouts: layouts::with_edits(&session.run.shown.base, &session.history.edits),
            basis: RowsBasis::of(&session.history, &wizard),
            ..session.run.shown.clone()
        };
        ShownLayouts {
            plan,
            poses: Some(PoseSnapshot {
                planner: session.history.overrides.clone(),
                wizard,
            }),
            rows_were: Some(session.run.shown.basis.clone()),
            kind: ListKind::Refreshed,
        }
    };
    show_layouts(host, state);
}

/// Whether the rows on screen are out of date: the cutter changed a layout (a re-fit, a turn by
/// hand) or the pose of a stone (a box pose, a free pose, the wizard's orientation) since they
/// were worked out: the rows' orientation line is that of the stones as cut, and is formatted
/// again at once, before another action can refresh it.
pub(in crate::gui::rough_plan) fn rows_need_refresh(
    session: &crate::gui::rough_plan::session::Session,
    wizard: &crate::gui::rough_colour::store::PoseChoices,
) -> bool {
    let wanted = RowsBasis::of(&session.history, wizard);
    match session.run.asked_now() {
        // The list is about to be replaced.
        Some(Asked::Opening { seq }) if *seq == session.saved.open_seq => false,
        Some(Asked::Refresh(basis)) => *basis != wanted,
        // Empty while a run holds the list aside.
        _ => !session.run.shown.base.is_empty() && session.run.shown.basis != wanted,
    }
}

/// Mirrors the stone being turned by hand into the window. The turn ends when its list is gone,
/// another result is selected or the stone was locked.
pub(super) fn push(host: &Rc<Host>) {
    let selected = host.window.global::<RoughPlanModel>().get_selected_result();
    let stone = {
        let mut session = host.session.borrow_mut();
        if !turn_goes_on(&session, selected)
            && let Some(ended) = session.axis.free.take()
        {
            session.axis.stone_notes.clear(ended.key);
        }
        session
            .axis
            .free
            .as_ref()
            .and_then(|free| i32::try_from(free.key.stone).ok())
            .unwrap_or(-1)
    };
    host.window.global::<RoughPlanModel>().set_free_stone(stone);
}

#[cfg(test)]
pub(super) mod tests;
