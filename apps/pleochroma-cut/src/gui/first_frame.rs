//! Work that waits for the first rendered frame of a window.

use std::{cell::Cell, rc::Rc, time::Duration};

/// The work that waits for the first frame, until the frame took it.
type Pending = Rc<Cell<Option<Box<dyn FnOnce()>>>>;

/// Runs `f` once, on the UI thread, after `window` has drawn its first frame.
///
/// The renderer's `AfterRendering` notification marks the frame; `f` then runs from a zero-length
/// timer, outside the renderer's callback. A window whose renderer offers no such notification
/// (the software renderer, the UI harness) runs `f` from a zero-length timer, that is on the
/// first event-loop turn. Either way `f` runs exactly once and never before the event loop
/// turns.
pub fn run_after_first_frame(window: &slint::Window, f: impl FnOnce() + 'static) {
    let slot: Pending = Rc::new(Cell::new(Some(Box::new(f))));
    let on_frame = Rc::clone(&slot);
    let registered = window.set_rendering_notifier(move |state, _| {
        if matches!(state, slint::RenderingState::AfterRendering)
            && let Some(f) = on_frame.take()
        {
            slint::Timer::single_shot(Duration::ZERO, f);
        }
    });
    if registered.is_err() {
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(f) = slot.take() {
                f();
            }
        });
    }
}
