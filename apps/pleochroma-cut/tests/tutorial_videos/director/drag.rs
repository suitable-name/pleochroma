//! The one filmed drag: the pointer goes from one point to the other in one movement.

use super::Film;
use pleochroma_cut::harness_support::SecondaryWindow;
use pleochroma_cut_test_support::drag_path::DragPath;
use slint::{ComponentHandle, LogicalPosition, platform::WindowEvent};

impl Film<'_> {
    /// Moves the pointer from `from` to `to` (points of `window`) in one movement. The button is
    /// the caller's. After an error the cursor is the last point reached.
    ///
    /// # Errors
    ///
    /// The window is not shown, the end cannot be uncovered, or the recorder fails.
    pub(crate) fn drag_along(
        &mut self,
        window: Option<SecondaryWindow>,
        from: (f32, f32),
        to: (f32, f32),
    ) -> Result<(), String> {
        if window.is_none() {
            self.uncover(to)?;
        }
        let target = self.drawn(window)?;
        let path = DragPath::new(target.frame(from), target.frame(to), self.cfg.fps);
        let attached = self.attached.is_some();
        let surface = target.window(self.ui.window());
        let origin = target.origin;
        let cursor = &mut self.cursor;
        self.rec.drag(&path, |point| {
            *cursor = point;
            // The recorder gives a move to the window under the cursor, and a drag may leave
            // its own window: the dragged one gets its move too.
            if attached {
                surface.dispatch_event(WindowEvent::PointerMoved {
                    position: LogicalPosition::new(point.0 - origin.0, point.1 - origin.1),
                });
            }
        })
    }
}
