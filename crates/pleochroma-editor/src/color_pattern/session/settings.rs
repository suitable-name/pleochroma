//! The pattern-wide, stage, history and button arms of [`PatternSession::apply`]: the axis and
//! its Tilt and Turn, the size rule, the boundary softness, the view switch, Undo and Redo, and
//! Cancel, Discard and Save.

use super::{
    Close, PatternContext, PatternSession, PatternTarget, Turn, VIEW_CRYSTAL, VIEW_SLICE,
    VIEW_STONE, same,
};
use crate::color_pattern::{
    colors::fill_from_cache,
    edit,
    model::{
        AXIS_CUSTOM, axis_for_index, axis_from_deg, f32_of, softness_from_slider,
        softness_to_slider, tilt_turn_deg,
    },
    undo::EditKey,
};
use pleochroma_cut_core::{
    material::pattern::{PatternAxis, TemplateId},
    rough_plan::colour_fit::zones::ZoneParameter,
};

/// One move of a Cross-Section handle drag: the first move that changes the pattern records
/// the drag's one undo step, later moves add none.
pub(super) fn drag_handle(
    session: &mut PatternSession,
    zone: usize,
    parameter: ZoneParameter,
    value: f64,
    now_ms: f64,
) -> Turn {
    let Some(next) = edit::with_param(&session.pattern, zone, parameter, value) else {
        return Turn::none();
    };
    if next == session.pattern {
        return Turn::none();
    }
    if !session.dragging {
        let before = session.snapshot();
        session.undo.begin_group(before, now_ms);
        session.dragging = true;
    }
    session.pattern = next;
    session.open.confirm_discard = false;
    Turn::changed()
}

/// The end of a handle gesture.
pub(super) const fn drag_end(session: &mut PatternSession) -> Turn {
    session.undo.break_run();
    Turn::none()
}

/// The axis menu.
pub(super) fn axis_changed(
    session: &mut PatternSession,
    index: i32,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    if matches!(session.pattern.axis, PatternAxis::Frame { .. }) {
        return Turn::none();
    }
    if let Some(axis) = axis_for_index(index) {
        let was_custom = session.choices.custom_axis;
        session.choices.custom_axis = false;
        let next = edit::with_axis(&session.pattern, axis);
        let changed = session.edit(next, None, now_ms, path_mm);
        return Turn {
            changed: changed || was_custom,
            edited: changed,
            ..Turn::none()
        };
    }
    let was_custom = session.choices.custom_axis;
    session.choices.custom_axis = index == AXIS_CUSTOM;
    // Custom is a fixed tilt and turn; a pattern that still follows the Crystal Axis would
    // ignore the sliders, so choosing Custom ends the following (one undo step) and starts
    // from the table normal.
    let changed = if index == AXIS_CUSTOM {
        let next = edit::with_custom_axis(&session.pattern);
        session.edit(next, None, now_ms, path_mm)
    } else {
        false
    };
    Turn {
        changed: changed || was_custom != session.choices.custom_axis,
        edited: changed,
        ..Turn::none()
    }
}

/// The Tilt and Turn sliders of the Custom axis (Advanced), in degrees.
pub(super) fn tilt_turn_changed(
    session: &mut PatternSession,
    tilt: f64,
    turn: f64,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let next = (|| {
        // An imported frame and "Follows Crystal Axis" have no tilt and turn of their own.
        if matches!(
            session.pattern.axis,
            PatternAxis::Frame { .. } | PatternAxis::FollowsCrystalAxis
        ) {
            return None;
        }
        let (now_tilt, now_turn) = tilt_turn_deg(&session.pattern.axis);
        if same(now_tilt, tilt) && same(now_turn, turn) {
            return None;
        }
        edit::with_axis(&session.pattern, axis_from_deg(tilt, turn))
    })();
    let changed = session.edit(next, Some(EditKey::TiltTurn), now_ms, path_mm);
    Turn::edited(changed)
}

/// "Scales With Stone" (`true`) or "Fixed in mm".
pub(super) fn scale_mode_changed(
    session: &mut PatternSession,
    relative: bool,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let next = edit::with_scale_mode(&session.pattern, relative, ctx.stone_width_mm);
    let changed = session.edit(next, None, now_ms, path_mm);
    Turn::edited(changed)
}

/// The boundary slider (0 sharp to 1 soft).
pub(super) fn softness_changed(
    session: &mut PatternSession,
    slider: f64,
    ctx: &PatternContext<'_>,
    now_ms: f64,
    path_mm: f64,
) -> Turn {
    let relative = session.pattern.relative_to_stone;
    let width = ctx.stone_width_mm;
    // The slider's property holds an `f32`; a reading that echoes a value Rust wrote is the
    // same number after the same narrowing.
    let reading = f32_of(slider);
    let next = (|| {
        let current = softness_to_slider(session.pattern.softness, relative, width);
        if same(f64::from(current), f64::from(reading)) {
            return None;
        }
        edit::with_softness(
            &session.pattern,
            softness_from_slider(reading, relative, width),
        )
    })();
    let changed = session.edit(next, Some(EditKey::Softness), now_ms, path_mm);
    Turn::edited(changed)
}

/// The view switch (0 Stone, 1 Slice, 2 Crystal). Stone needs an open design; without one the
/// Slice is shown.
pub(super) fn view_changed(session: &mut PatternSession, view: i32) -> Turn {
    let asked = view.clamp(VIEW_STONE, VIEW_CRYSTAL);
    // Remembered also when the Slice stands in for a missing design.
    session.choices.view = Some(asked);
    session.view = if asked == VIEW_STONE && !session.design_open {
        VIEW_SLICE
    } else {
        asked
    };
    Turn::changed()
}

/// The inset was clicked: the other picture becomes the main one. Slice and Crystal swap with
/// the stone (Slice with Crystal when no design is open); the Crystal view swaps with the slice.
pub(super) fn swap_views(session: &mut PatternSession) -> Turn {
    session.view = match session.view {
        VIEW_STONE | VIEW_CRYSTAL => VIEW_SLICE,
        _ if session.design_open => VIEW_STONE,
        _ => VIEW_CRYSTAL,
    };
    session.choices.view = Some(session.view);
    Turn::changed()
}

/// The slice rail (0 to 1 along the axis).
pub(super) fn slice_changed(session: &mut PatternSession, position: f64) -> Turn {
    let position = f32_of(position.clamp(0.0, 1.0));
    if (session.slice_pos - position).abs() > f32::EPSILON {
        session.slice_pos = position;
        return Turn::changed();
    }
    Turn::none()
}

/// Takes the last undo step back.
pub(super) fn undo(session: &mut PatternSession, path_mm: f64) -> Turn {
    let current = session.snapshot();
    let changed = match session.undo.undo(current) {
        Some(mut previous) => {
            let _ = fill_from_cache(&mut previous.pattern, &session.cache, path_mm);
            session.put_step(previous);
            session.open.confirm_discard = false;
            true
        }
        None => false,
    };
    Turn::edited(changed)
}

/// Brings back the step Undo took.
pub(super) fn redo(session: &mut PatternSession, path_mm: f64) -> Turn {
    let current = session.snapshot();
    let changed = match session.undo.redo(current) {
        Some(mut next) => {
            let _ = fill_from_cache(&mut next.pattern, &session.cache, path_mm);
            session.put_step(next);
            session.open.confirm_discard = false;
            true
        }
        None => false,
    };
    Turn::edited(changed)
}

/// Cancel (and Escape and the title bar): closes the gallery, then asks before discarding edits,
/// else asks to close. The caller handles an open picker first.
pub(super) fn cancel(session: &mut PatternSession) -> Turn {
    if session.open.gallery {
        session.leave_gallery();
        return Turn::changed();
    }
    if session.dirty() {
        session.open.confirm_discard = true;
        return Turn::changed();
    }
    Turn {
        close: Some(Close::Now),
        ..Turn::none()
    }
}

/// "Discard" in the discard bar.
pub(super) fn discard_confirmed() -> Turn {
    Turn {
        close: Some(Close::Now),
        ..Turn::none()
    }
}

/// "Keep Editing" in the discard bar.
pub(super) fn discard_declined(session: &mut PatternSession) -> Turn {
    session.open.confirm_discard = false;
    Turn::changed()
}

/// Save (and Done): validates the pattern and hands it to the caller to store, then to close.
pub(super) fn save(session: &PatternSession, ctx: &PatternContext<'_>) -> Turn {
    if !session.can_store(ctx) {
        return Turn::none();
    }
    // The Watermelon lesson's result: the template picked here is still what is stored, and
    // it goes to a material.
    let watermelon = session.choices.watermelon_picked
        && session.pattern.template == Some(TemplateId::Watermelon)
        && matches!(session.target, PatternTarget::Material { .. });
    Turn {
        close: Some(Close::AfterSave),
        save: Some(session.pattern.clone()),
        save_event: watermelon.then_some(crate::guide::viewing_events::PATTERN_WATERMELON_SAVED),
        ..Turn::none()
    }
}
