//! Resting the pointer on a control. The text of a tooltip cannot be read, so the open ones are
//! counted.

use pleochroma_cut_ui_units::{ElementHandle, pump};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::WindowEvent,
    private_unstable_api::re_exports::{WindowInner, WindowKind},
};

/// Rests the pointer on the middle of `element` and counts the tooltips that are open then.
pub fn tooltips_over<C: ComponentHandle>(ui: &C, element: &ElementHandle) -> usize {
    let (at, size) = (element.absolute_position(), element.size());
    ui.window().dispatch_event(WindowEvent::PointerExited);
    pump(100);
    tooltips_at(
        ui,
        LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0),
    )
}

/// Moves the pointer to `position`, rests it there and counts the tooltips that are open then.
pub fn tooltips_at<C: ComponentHandle>(ui: &C, position: LogicalPosition) -> usize {
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    pump(1500);
    WindowInner::from_pub(ui.window())
        .active_popups()
        .iter()
        .filter(|popup| matches!(popup.window_kind, WindowKind::ToolTip))
        .count()
}
