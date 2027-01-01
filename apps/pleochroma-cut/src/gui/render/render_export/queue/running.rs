//! The export that runs now, held as window state: Cancel reaches it here, its end lets go of
//! it, and a closed window cancels it.

use super::{ExportQueue, start_next_export_job};
use crate::{MainWindow, bridge::render_thread::RenderContext, gui::window_local::window_local};
use std::sync::{Arc, Mutex, PoisonError};

/// The export that runs now, for Cancel. Dropping it cancels the export.
#[derive(Default)]
pub(super) struct RunningExport(pub(super) Option<Arc<Mutex<ExportQueue>>>);

window_local! {
    /// The running export; it keeps the render context.
    pub(super) static RUNNING: RunningExport, holds: |running| running.0.is_some();
}

impl RunningExport {
    /// Stops the whole queue and the picture that renders now. It locks the queue.
    pub(super) fn cancel(&self) {
        let Some(queue) = &self.0 else {
            return;
        };
        let mut q = queue.lock().unwrap_or_else(PoisonError::into_inner);
        q.cancelled = true;
        if let Some(handle) = &q.current_handle {
            handle.cancel();
        }
    }
}

impl Drop for RunningExport {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Holds `queue` as the running export and starts its first picture.
pub(in crate::gui::render::render_export) fn begin_queue(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    queue: ExportQueue,
) {
    let queue = Arc::new(Mutex::new(queue));
    RUNNING.set(RunningExport(Some(Arc::clone(&queue))));
    start_next_export_job(ui, render_ctx, &queue);
}

/// Cancels the running export, when there is one.
pub(in crate::gui::render::render_export) fn cancel_running() {
    RUNNING.with(RunningExport::cancel);
}

/// Lets go of the finished export. Never call it while the queue is locked.
pub(super) fn forget() {
    RUNNING.set(RunningExport::default());
}

/// Whether an export is held as running.
#[cfg(feature = "ui-harness")]
pub(in crate::gui) fn running_is_held() -> bool {
    RUNNING.peek(|running| running.0.is_some())
}
