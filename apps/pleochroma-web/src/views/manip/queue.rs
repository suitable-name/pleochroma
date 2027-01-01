//! The coalesce-on-post, drain-on-a-16-ms-timer queue a handle drag posts its pointer values
//! into, so a burst of pointer moves costs ONE apply/replan per frame.
//!
//! The web counterpart of the desktop's `EditIntentQueue`: the same
//! `EditIntent::merge` decides how a new value folds into the pending one, and the same
//! `DRAIN_INTERVAL` paces the drain. The timer starts on the first post of a burst and
//! stops itself on the first tick that finds nothing pending. A Crystal Axis handle drag posts
//! its newest logical pointer point into the same timer ([`post_axis`]): only the newest
//! position of each 16 ms frame is applied.

use super::{axis_drag, drag};
use crate::app::Ctx;
use pleochroma_editor::edit_intent::{DRAIN_INTERVAL, EditIntent, EditIntentQueue};
use slint::{Timer, TimerMode};
use std::cell::RefCell;

thread_local! {
    /// The intent waiting for the next tick.
    static PENDING: RefCell<EditIntentQueue> = RefCell::new(EditIntentQueue::default());
    /// The newest pointer point of a Crystal Axis handle drag waiting for the next tick.
    static AXIS_POINT: RefCell<Option<(f32, f32)>> = const { RefCell::new(None) };
    /// The drain timer.
    static DRAIN: Timer = Timer::default();
}

/// Coalesces `intent` into whatever is pending (see `EditIntent::merge`), and starts the
/// drain timer if the queue was empty (this is the first post of a new burst).
pub(super) fn post(ctx: &Ctx, intent: EditIntent) {
    // The drain timer runs from the first post of a burst until a tick finds nothing pending.
    let displaced = PENDING.with(|cell| cell.borrow_mut().post(intent));
    // An older edit that could not merge is applied now, in posting order, with the
    // queue's borrow released.
    if let Some(older) = displaced {
        drag::apply_intent(ctx, &older);
    }
    start_timer(ctx);
}

/// Keeps `point`, the newest logical pointer position of a Crystal Axis handle drag, for the
/// next tick, and starts the drain timer if it is not running.
pub(super) fn post_axis(ctx: &Ctx, point: (f32, f32)) {
    AXIS_POINT.with(|cell| *cell.borrow_mut() = Some(point));
    start_timer(ctx);
}

/// Takes the Crystal Axis drag's pending pointer point (a release flushes it directly).
pub(super) fn take_axis() -> Option<(f32, f32)> {
    AXIS_POINT.with(|cell| cell.borrow_mut().take())
}

/// Starts the drain timer unless it is already running and will pick up the pending value.
fn start_timer(ctx: &Ctx) {
    if DRAIN.with(Timer::running) {
        return;
    }
    let ctx = ctx.clone();
    DRAIN.with(|timer| timer.start(TimerMode::Repeated, DRAIN_INTERVAL, move || tick(&ctx)));
}

/// One drain tick: applies what is pending, or stops the timer when nothing is.
fn tick(ctx: &Ctx) {
    let point = AXIS_POINT.with(|cell| cell.borrow_mut().take());
    let intent = PENDING.with(|cell| cell.borrow_mut().drain());
    if point.is_none() && intent.is_none() {
        DRAIN.with(Timer::stop);
        return;
    }
    if let Some(point) = point {
        axis_drag::apply_point(ctx, point);
    }
    if let Some(intent) = intent {
        drag::apply_intent(ctx, &intent);
    }
}

/// Drops whatever is pending (a drag ended: its last value was applied directly).
pub(super) fn clear() {
    PENDING.with(|cell| drop(cell.borrow_mut().drain()));
    AXIS_POINT.with(|cell| {
        let _ = cell.borrow_mut().take();
    });
    DRAIN.with(Timer::stop);
}
