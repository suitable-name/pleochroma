//! Running a step of the locate windows on a worker thread.
//!
//! The windows own the tickets and the busy state; this is only the thread: it runs the work
//! (a panic in it becomes an error message, so a window never waits for an answer that will
//! not come) and hands the result to the UI thread through the window's event loop, unless the
//! window is gone by then.

use crate::gui::background::{run_in_background, settled};
use slint::ComponentHandle;

/// Runs the work off the window thread and delivers its result or the reason it was lost.
pub(super) fn spawn<W: ComponentHandle + 'static, T: Send + 'static>(
    window: &W,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    deliver: impl FnOnce(Result<T, String>) + 'static,
) {
    run_in_background("locate-job", window, work, move |_window, answer| {
        deliver(settled(answer, "The step could not be finished"));
    });
}
