//! Fitting the planner window to its monitor, once, when it is first shown.

use super::Host;
use slint::{ComponentHandle, Timer};
use std::{rc::Rc, time::Duration};

/// Fits the window to its monitor once, on the first show. The window needs to be shown: its
/// platform window exists from the first event-loop turn on.
pub(super) fn fit_on_first_show(host: &Rc<Host>) {
    if host.size_fitted.replace(true) {
        return;
    }
    let weak = host.window.as_weak();
    Timer::single_shot(Duration::ZERO, move || {
        if let Some(window) = weak.upgrade() {
            crate::gui::window_sizing::fit_to_monitor(&window);
        }
    });
}
