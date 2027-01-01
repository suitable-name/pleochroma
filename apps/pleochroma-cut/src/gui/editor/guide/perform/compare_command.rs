//! One guide press may wait for the real Baseline comparison it dispatched.

use super::{CMD_COMPARE, MainWindow, SERIAL, commands, run_is_live};
use crate::gui::editor::callbacks::{CompareQuestion, baseline_marker};
use slint::{ComponentHandle, Weak};
use std::rc::{Rc, Weak as WeakRequest};

/// The guide run and window that asked for a comparison.
pub(in crate::gui::editor) struct GuideCompare {
    serial: u64,
    owner: Weak<MainWindow>,
}

impl GuideCompare {
    /// Whether a reply may still act for this press on this window.
    pub(in crate::gui::editor) fn holds(&self, ui: &MainWindow) -> bool {
        self.owner.upgrade().is_some_and(|owner| {
            std::ptr::eq(owner.window(), ui.window()) && run_is_live(ui, self.serial)
        })
    }
}

crate::gui::window_local::window_local! {
    /// Available only while the recipe is synchronously calling Compare to Baseline.
    static DISPATCH: Option<GuideCompare>, holds: |_| false;

    /// A weak reference to the actual request. A dropped worker reply ends the wait, too.
    static IN_FLIGHT: Option<WeakRequest<CompareQuestion>>, holds: |_| false;
}

struct Dispatch;

impl Drop for Dispatch {
    fn drop(&mut self) {
        DISPATCH.set(None);
    }
}

impl Dispatch {
    fn begin(ui: &MainWindow) -> Self {
        DISPATCH.set(Some(GuideCompare { serial: SERIAL.get(), owner: ui.as_weak() }));
        Self
    }
}

pub(super) fn execute(ui: &MainWindow) -> Result<(), String> {
    dispatch(ui, || commands::run_unlocked(ui, CMD_COMPARE))
}

pub(super) fn dispatch<T>(ui: &MainWindow, run: impl FnOnce() -> T) -> T {
    let _dispatch = Dispatch::begin(ui);
    run()
}

/// Claims the dispatch once, when the normal Compare callback receives it.
pub(in crate::gui::editor) fn claim_guide_compare(ui: &MainWindow) -> Option<GuideCompare> {
    if DISPATCH.peek(|dispatch| dispatch.as_ref().is_some_and(|dispatch| dispatch.holds(ui))) {
        DISPATCH.take()
    } else {
        None
    }
}

/// Allows the run to wait for this accepted request's reply without keeping it alive.
pub(in crate::gui::editor) fn track_guide_compare(question: &Rc<CompareQuestion>) {
    IN_FLIGHT.set(Some(Rc::downgrade(question)));
}

/// A guided answer is accepted only while the same request is tracked.
pub(in crate::gui::editor) fn tracks_guide_compare(question: &CompareQuestion) -> bool {
    IN_FLIGHT.peek(|current| {
        current.as_ref().is_some_and(|current| std::ptr::eq(current.as_ptr(), question))
    })
}

pub(super) fn clear() {
    IN_FLIGHT.set(None);
}

pub(super) fn pending(ui: &MainWindow) -> bool {
    let question = IN_FLIGHT.peek(|current| current.as_ref().and_then(WeakRequest::upgrade));
    let pending = question.is_some_and(|question| question.guide_is_waiting(ui, baseline_marker().0));
    if !pending {
        clear();
    }
    pending
}
