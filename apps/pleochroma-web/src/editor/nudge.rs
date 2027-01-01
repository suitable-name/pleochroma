//! Angle editing in the tier table: the inline angle cell's commit and the nudge (Up /
//! Down in the open editor, the wheel).
//!
//! - **Commit** (`EditorSession::set_tier_angle_from_text`): the text is parsed like the
//!   tier form's Angle field; a bit-identical value spends no undo step ("No change.").
//! - **Nudge** (`EditorSession::nudge_angles`): one `Edit::RetargetAngles` keyed by the
//!   target set, coalesced on `performance.now()` so a burst of ticks is ONE undo step. A
//!   nudge of a row inside a multi-selection of two or more moves the whole group. A nudge
//!   that would cross 0 degrees stops there (it would silently move the tier into the
//!   other block) and says so.
//!
//! Wheel ticks and key repeats arrive faster than a frame, so they are also coalesced at
//! the source ([`EditIntent`]): ticks on the same targets are summed and applied once per
//! [`DRAIN_INTERVAL`].

use super::{
    edit::{Dirty, finish_edit, with_app},
    table,
};
use crate::{
    TierTableModel,
    app::{
        Ctx, coalesce_now,
        push::{MessageKind, show_message},
    },
};
use pleochroma_cut_core::EditError;
use pleochroma_editor::{
    EditorSession,
    edit_intent::{DRAIN_INTERVAL, EditIntent, EditIntentQueue},
    loading::eval_number,
    nudge_stop_message,
    session::{InlineAngle, NudgeOutcome},
    slider_ranges::stepped_angle_text,
};
use slint::{Timer, TimerMode};
use std::cell::RefCell;

thread_local! {
    /// The nudge waiting for the next drain.
    static PENDING: RefCell<EditIntentQueue> = RefCell::new(EditIntentQueue::default());
    /// Fires the drain one [`DRAIN_INTERVAL`] after the first tick of a burst.
    static DRAIN: Timer = Timer::default();
}

// The relation helpers are pure and native-tested in `pleochroma_web_core::rows`.
pub use pleochroma_web_core::rows::{driven_refusal, with_followers};

/// The inline cell's Enter / focus-loss commit for tier `index`.
///
/// A concave row is refused with a pointer to its form (see [`table::editable_tier`]): its
/// angle is edited there. A tier whose angle follows a relation takes no plain angle: text
/// that is not itself a relation (`=...`) is refused, naming the tier that drives it.
///
/// `false`: the text was not taken (a row that takes no angle, a driven tier or an unreadable
/// text), and the reason is on screen.
pub fn commit_angle(ctx: &Ctx, index: i32, text: &str) -> bool {
    let Some(index) = table::editable_tier(ctx, index, "Inline angle editing") else {
        return false;
    };
    let refusal = (!text.trim_start().starts_with('='))
        .then(|| {
            ctx.state
                .borrow()
                .design
                .as_ref()
                .and_then(|d| driven_refusal(&d.session.design, index))
        })
        .flatten();
    if let Some(message) = refusal {
        show_message(ctx, MessageKind::Info, &message);
        return false;
    }
    let result = with_app(ctx, |app| {
        Some(
            app.design
                .as_mut()?
                .session
                .set_tier_angle_from_text(index, text),
        )
    });
    match result {
        None | Some(Ok(InlineAngle::Missing)) => {}
        // Without a message a committed-but-unchanged edit would be indistinguishable
        // from a dropped one.
        Some(Ok(InlineAngle::NoChange)) => show_message(ctx, MessageKind::Info, "No change."),
        Some(Ok(InlineAngle::Applied(_))) => finish_edit(ctx, Dirty::one(index)),
        Some(Err(message)) => {
            show_message(ctx, MessageKind::Error, &message);
            return false;
        }
    }
    true
}

/// The rows a nudge anchored at row `anchor` moves: the whole multi-selection when the
/// anchor belongs to a group of two or more, else just the anchor.
fn nudge_targets(ctx: &Ctx, anchor: i32) -> Vec<usize> {
    let app = ctx.state.borrow();
    let multi = app
        .design
        .as_ref()
        .map(|d| &d.session.multi_selected)
        .filter(|m| m.len() > 1);
    match (usize::try_from(anchor).ok(), multi) {
        (Some(anchor), Some(multi)) if multi.contains(&anchor) => multi.iter().copied().collect(),
        (Some(anchor), _) => vec![anchor],
        (None, _) => Vec::new(),
    }
}

/// Posts a nudge of `delta_deg` for the rows anchored at `anchor`; it is applied by the
/// next drain, summed with every tick that arrives before it.
fn post_nudge(ctx: &Ctx, anchor: i32, delta_deg: f32) {
    // A concave anchor never reaches the queue.
    if anchor >= 0 && table::editable_tier(ctx, anchor, "Angle nudging").is_none() {
        return;
    }
    let targets = nudge_targets(ctx, anchor);
    if targets.is_empty() {
        return;
    }
    let intent = EditIntent::NudgeAngle {
        targets,
        delta_deg: f64::from(delta_deg),
    };
    // An older nudge on other targets cannot merge: it is applied now, in posting order,
    // with the queue's borrow already released.
    let displaced = PENDING.with(|cell| cell.borrow_mut().post(intent));
    if let Some(older) = displaced {
        apply_nudge(ctx, older);
    }
    let c = ctx.clone();
    DRAIN.with(|timer| {
        if !timer.running() {
            timer.start(TimerMode::SingleShot, DRAIN_INTERVAL, move || drain(&c));
        }
    });
}

/// A posted nudge still holds row numbers until its single-shot timer drains it.
pub(super) fn pending() -> bool {
    DRAIN.with(Timer::running)
}

/// Applies a waiting nudge at once, without its timer.
pub(super) fn flush(ctx: &Ctx) {
    DRAIN.with(Timer::stop);
    drain(ctx);
}

/// Applies the pending nudge: one edit for the whole burst, with the zero-crossing clamp
/// judged against the tiers' angles NOW.
fn drain(ctx: &Ctx) {
    let Some(intent) = PENDING.with(|cell| cell.borrow_mut().drain()) else {
        return;
    };
    apply_nudge(ctx, intent);
}

/// Applies one nudge `intent` (any other kind is not this queue's).
fn apply_nudge(ctx: &Ctx, intent: EditIntent) {
    let EditIntent::NudgeAngle { targets, delta_deg } = intent else {
        return;
    };
    move_angles(ctx, targets, |session, free| {
        session.nudge_displayed_angles(free, delta_deg, coalesce_now())
    });
}

/// Moves the angles of the rows `targets` with `edit`, leaving out the tiers that follow a
/// relation, then refreshes and says what stopped. Returns whether an angle moved.
fn move_angles(
    ctx: &Ctx,
    targets: Vec<usize>,
    edit: impl FnOnce(&mut EditorSession, &[usize]) -> Result<Option<NudgeOutcome>, EditError>,
) -> bool {
    // A tier whose angle follows a relation takes no direct nudge: say which one and why,
    // and nudge the free tiers of the group as usual.
    let (driven, targets): (Vec<usize>, Vec<usize>) = {
        let app = ctx.state.borrow();
        match app.design.as_ref() {
            Some(design) => targets
                .iter()
                .copied()
                .partition(|&tier| design.session.design.is_tier_driven(tier)),
            None => (Vec::new(), targets),
        }
    };
    let refusal = driven.first().and_then(|&tier| {
        ctx.state
            .borrow()
            .design
            .as_ref()
            .and_then(|d| driven_refusal(&d.session.design, tier))
    });
    if targets.is_empty() {
        if let Some(message) = refusal {
            show_message(ctx, MessageKind::Info, &message);
        }
        return false;
    }
    // The delta moves the number the row SHOWS (a pavilion angle is printed without its
    // minus sign).
    let result = with_app(ctx, |app| Some(edit(&mut app.design.as_mut()?.session, &targets)));
    match result {
        None | Some(Ok(None)) => false,
        Some(Ok(Some(outcome))) => {
            // The tiers that follow a nudged tier moved with it.
            let dirty = ctx.state.borrow().design.as_ref().map_or_else(
                || targets.iter().copied().collect(),
                |d| with_followers(&d.session.design, targets.iter().copied()),
            );
            if outcome.change.is_some() {
                finish_edit(ctx, Dirty::Tiers(dirty));
            }
            // The angle's sign says which block a tier belongs to, so a nudge that would
            // cross zero is clamped instead (and 90 degrees is the top); explain the stop.
            if let Some(message) = nudge_stop_message(&outcome) {
                show_message(ctx, MessageKind::Info, &message);
            }
            // Last, so it is the message left on screen: part of the group did not move.
            if let Some(message) = refusal {
                show_message(ctx, MessageKind::Info, &message);
            }
            outcome.change.is_some()
        }
        Some(Err(e)) => {
            show_message(ctx, MessageKind::Error, &e.to_string());
            false
        }
    }
}

/// The multi-select bar's Offset: moves every ticked tier by the typed degrees, as one undo
/// step of its own. Says whether an angle moved; when none did, the reason is on screen.
fn offset_selected(ctx: &Ctx, text: &str) -> bool {
    // A wheel nudge that is still waiting lands first.
    drain(ctx);
    let ticked: Vec<usize> = ctx
        .state
        .borrow()
        .design
        .as_ref()
        .map_or_default(|d| d.session.multi_selected.iter().copied().collect());
    if ticked.len() < 2 {
        show_message(
            ctx,
            MessageKind::Info,
            "Tick two or more tiers first, then press Offset.",
        );
        return false;
    }
    let degrees = match eval_number(text, None) {
        Ok(degrees) if degrees.is_finite() => degrees,
        Ok(_) => {
            show_message(ctx, MessageKind::Error, "Offset must be a finite number.");
            return false;
        }
        Err(error) => {
            show_message(ctx, MessageKind::Error, &error.message("Offset", text));
            return false;
        }
    };
    if degrees == 0.0 {
        show_message(
            ctx,
            MessageKind::Info,
            "Offset 0 changes nothing. Type another number.",
        );
        return false;
    }
    move_angles(ctx, ticked, |session, free| {
        session.offset_displayed_angles(free, degrees)
    })
}

/// Wires the inline-edit callbacks of `TierTableModel`.
pub fn wire(model: &TierTableModel<'_>, ctx: &Ctx) {
    let c = ctx.clone();
    model.on_commit_angle(move |index, text| commit_angle(&c, index, &text));
    let c = ctx.clone();
    model.on_nudge(move |index, delta| post_nudge(&c, index, delta));
    let c = ctx.clone();
    model.on_offset_selected(move |text| offset_selected(&c, &text));
    model.on_stepped_angle_text(|current, delta| {
        stepped_angle_text(&current, f64::from(delta))
            .unwrap_or_default()
            .into()
    });
}
