//! The lesson's real double click: two press and release pairs on one point.
use crate::{debug_log, director::Film, pacing, support::app::pump};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;

impl Film<'_> {
    /// Double clicks the point with the pointer events the app itself receives.
    pub(super) fn double_click_at(&mut self, point: (f32, f32)) -> Result<(), String> {
        self.uncover(point)?;
        self.rec.hold(pacing::BEFORE_CLICK)?;
        let window = self.ui.window();
        let position = LogicalPosition::new(point.0, point.1);
        debug_log::pointer("click", window, point, (0.0, 0.0), "double click");
        window.dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        window.dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
        pump(20);
        self.rec.hold(Duration::from_millis(80))?;
        window.dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        window.dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
        self.cursor = point;
        self.rec.click()?;
        pump(60);
        Ok(())
    }
}
